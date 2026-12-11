package analyzer

import (
	"go/ast"
	"go/constant"
	"go/types"
	"reflect"
	"strings"

	"golang.org/x/tools/go/analysis"

	"github.com/jirikuncar/sqlty/go/engine"
)

const pgxPath = "github.com/jackc/pgx/v5"

type namedArg struct {
	name string
	typ  types.Type
	fits func(want types.Type) bool
}

func boundArgs(pass *analysis.Pass, args []ast.Expr) (*engine.Bound, []namedArg) {
	if named := sqlNamed(pass, args); named != nil {
		return &engine.Bound{By: "sql-named", Names: argNames(named)}, named
	}
	for i, arg := range args {
		of, named, ok := pgxNamed(pass, arg)
		if ok {
			return &engine.Bound{By: "pgx", Of: of, Strict: strings.HasPrefix(of, "pgx.Strict"), Names: argNames(named), After: len(args) - i - 1}, named
		}
		if !isOption(pass.TypesInfo.TypeOf(arg)) {
			return nil, nil
		}
	}
	return nil, nil
}

func argNames(named []namedArg) []string {
	if named == nil {
		return nil
	}
	names := make([]string, 0, len(named))
	for _, n := range named {
		names = append(names, n.name)
	}
	return names
}

func pgxNamed(pass *analysis.Pass, arg ast.Expr) (string, []namedArg, bool) {
	if call, ok := ast.Unparen(arg).(*ast.CallExpr); ok && len(call.Args) == 1 {
		fn, ok := callee(pass, call).(*types.Func)
		if ok && fn.Pkg() != nil && fn.Pkg().Path() == pgxPath && strings.HasSuffix(fn.Name(), "StructArgs") {
			return "pgx." + fn.Name(), structArgs(pass.TypesInfo.TypeOf(call.Args[0])), true
		}
	}
	t := pass.TypesInfo.TypeOf(arg)
	n, ok := types.Unalias(t).(*types.Named)
	if ok && n.Obj().Pkg() != nil && n.Obj().Pkg().Path() == pgxPath && strings.HasSuffix(n.Obj().Name(), "NamedArgs") {
		return "pgx." + n.Obj().Name(), mapArgs(pass, arg), true
	}
	return types.TypeString(t, (*types.Package).Name), nil, rewrites(t)
}

func rewrites(t types.Type) bool {
	method, _, _ := types.LookupFieldOrMethod(t, false, nil, "RewriteQuery")
	fn, ok := method.(*types.Func)
	if !ok || fn.Signature().Params().Len() != 4 {
		return false
	}
	conn, ok := fn.Signature().Params().At(1).Type().(*types.Pointer)
	return ok && isPgx(conn.Elem(), "Conn")
}

func isPgx(t types.Type, name string) bool {
	n, ok := types.Unalias(t).(*types.Named)
	return ok && n.Obj().Pkg() != nil && n.Obj().Pkg().Path() == pgxPath && n.Obj().Name() == name
}

func mapArgs(pass *analysis.Pass, arg ast.Expr) []namedArg {
	lit, ok := ast.Unparen(arg).(*ast.CompositeLit)
	if !ok {
		return nil
	}
	named := make([]namedArg, 0, len(lit.Elts))
	for _, e := range lit.Elts {
		kv := e.(*ast.KeyValueExpr)
		key := pass.TypesInfo.Types[kv.Key].Value
		if key == nil || key.Kind() != constant.String {
			return nil
		}
		named = append(named, namedArg{constant.StringVal(key), pass.TypesInfo.TypeOf(kv.Value), func(want types.Type) bool { return fitsArg(pass, kv.Value, want) }})
	}
	return named
}

func structArgs(t types.Type) []namedArg {
	if ptr, ok := t.Underlying().(*types.Pointer); ok {
		t = ptr.Elem()
	}
	st, ok := t.Underlying().(*types.Struct)
	if !ok {
		return nil
	}
	named := []namedArg{}
	seen := map[string]bool{}
	for i := range st.NumFields() {
		f := st.Field(i)
		tag, tagged := reflect.StructTag(st.Tag(i)).Lookup("db")
		tag, _, _ = strings.Cut(tag, ",")
		embedded := f.Type()
		if ptr, ok := embedded.Underlying().(*types.Pointer); ok {
			embedded = ptr.Elem()
		}
		_, nested := embedded.Underlying().(*types.Struct)
		if !f.Exported() || f.Embedded() && nested || tag == "-" {
			continue
		}
		name := f.Name()
		if tagged {
			name = tag
		}
		if name == "" || seen[name] {
			return nil
		}
		seen[name] = true
		named = append(named, namedArg{name, f.Type(), func(want types.Type) bool { return fitsType(f.Type(), want) }})
	}
	return named
}

func sqlNamed(pass *analysis.Pass, args []ast.Expr) []namedArg {
	named := make([]namedArg, 0, len(args))
	for _, arg := range args {
		call, ok := ast.Unparen(arg).(*ast.CallExpr)
		if !ok || len(call.Args) != 2 {
			return nil
		}
		fn, ok := callee(pass, call).(*types.Func)
		key := pass.TypesInfo.Types[call.Args[0]].Value
		if !ok || fn.Pkg() == nil || fn.Pkg().Path() != "database/sql" || fn.Name() != "Named" || key == nil {
			return nil
		}
		value := call.Args[1]
		named = append(named, namedArg{constant.StringVal(key), pass.TypesInfo.TypeOf(value), func(want types.Type) bool { return fitsArg(pass, value, want) }})
	}
	if len(named) == 0 {
		return nil
	}
	return named
}

func checkTyped(s *scope, call *ast.CallExpr, query ast.Expr, args []ast.Expr) {
	pass := s.pass
	p, _ := queryParams(pass, query)
	bound, named := boundArgs(pass, args)
	var q *engine.Query
	if sql, ok := s.sqlOf(query); ok && (bound != nil || strings.Contains(sql, "@")) {
		q = s.query(query, sql, engine.Declared{Signature: describeSignature(p), Call: &engine.Call{Bound: bound}})
	}
	if bound == nil && (q == nil || len(q.Judged) == 0) {
		checkArgs(pass, call, p, args)
	}
	if q == nil {
		return
	}
	reportJudged(pass, call.Pos(), q.Judged)
	tuple, ok := params(p)
	for i, at := range q.Bound {
		if !ok || at == nil || *at > tuple.Len() || named[i].fits(tuple.At(*at-1).Type()) {
			continue
		}
		report(pass, call.Pos(), "param-type-mismatch", "`%s` is %s, but %s expects %s", named[i].name, typeName(named[i].typ), typeName(p), typeName(tuple.At(*at-1).Type()))
	}
}
