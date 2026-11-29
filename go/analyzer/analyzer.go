// Package analyzer checks sqlty.SQL[R, P] queries against the schema with the sqlty engine.
package analyzer

import (
	"go/ast"
	"go/constant"
	"go/token"
	"go/types"
	"os"
	"path/filepath"
	"strings"
	"sync"
	"unicode"

	"golang.org/x/tools/go/analysis"

	"github.com/jirikuncar/sqlty/go/engine"
)

const (
	sqltyPath = "github.com/jirikuncar/sqlty/go"
	pgxqPath  = "github.com/jirikuncar/sqlty/go/pgxq"
)

// Analyzer reports sqlty.SQL queries whose row type R or parameters P do not fit the query.
var Analyzer = &analysis.Analyzer{
	Name: "sqlty",
	Doc:  "check sqlty.SQL[R, P] queries against the schema of sqlty.toml or pyproject.toml [tool.sqlty]",
	Run:  run,
}

var projects sync.Map

// projectFor is the project of the Go module that holds dir, opened once.
func projectFor(dir string) *engine.Project {
	root := dir
	for d := dir; ; d = filepath.Dir(d) {
		if _, err := os.Stat(filepath.Join(d, "go.mod")); err == nil {
			root = d
			break
		}
		if filepath.Dir(d) == d {
			break
		}
	}
	open, _ := projects.LoadOrStore(root, sync.OnceValue(func() *engine.Project { return engine.Open(root) }))
	return open.(func() *engine.Project)()
}

// sqlArgs returns R and P when t is sqlty.SQL[R, P].
func sqlArgs(t types.Type) (r, p types.Type, ok bool) {
	n, isNamed := types.Unalias(t).(*types.Named)
	if !isNamed || n.Obj().Name() != "SQL" || n.Obj().Pkg() == nil || n.Obj().Pkg().Path() != sqltyPath {
		return nil, nil, false
	}
	args := n.TypeArgs()
	return args.At(0), args.At(1), true
}

func isNoRows(t types.Type) bool {
	n, ok := types.Unalias(t).(*types.Named)
	return ok && n.Obj().Name() == "NoRows" && n.Obj().Pkg() != nil && n.Obj().Pkg().Path() == sqltyPath
}

func run(pass *analysis.Pass) (any, error) {
	for _, file := range pass.Files {
		ast.Inspect(file, func(node ast.Node) bool {
			call, ok := node.(*ast.CallExpr)
			if !ok {
				return true
			}
			if tv, ok := pass.TypesInfo.Types[call.Fun]; ok && tv.IsType() && len(call.Args) == 1 {
				if r, p, ok := sqlArgs(tv.Type); ok {
					checkQuery(pass, call.Args[0], r, p)
				}
				return true
			}
			checkCall(pass, call)
			return true
		})
	}
	return nil, nil
}

func checkQuery(pass *analysis.Pass, lit ast.Expr, r, p types.Type) {
	tv := pass.TypesInfo.Types[lit]
	if tv.Value == nil || tv.Value.Kind() != constant.String {
		pass.Reportf(lit.Pos(), "[dynamic-query] query is not a constant string, so it is not checked")
		return
	}
	sql := constant.StringVal(tv.Value)
	file := pass.Fset.File(lit.Pos()).Name()
	q, err := projectFor(filepath.Dir(file)).Query(file, sql)
	if err != nil {
		pass.Reportf(lit.Pos(), "[internal-error] %v", err)
		return
	}
	at := func(offset int) token.Pos {
		if b, ok := lit.(*ast.BasicLit); ok && strings.HasPrefix(b.Value, "`") {
			return b.Pos() + 1 + token.Pos(offset)
		}
		return lit.Pos()
	}
	for _, d := range q.Diagnostics {
		pass.Reportf(at(d.Start), "[%s] %s", d.Rule, d.Message)
	}
	checkRow(pass, lit, q, r)
	checkParams(pass, lit, q, p)
}

// fieldFor finds the field pgx.RowToStructByName scans column into: by db tag, else by
// name ignoring case and underscores.
func fieldFor(fields []*types.Var, tags []string, column string) int {
	for i, f := range fields {
		if tags[i] != "" {
			if strings.EqualFold(tags[i], column) {
				return i
			}
		} else if strings.EqualFold(strings.ReplaceAll(f.Name(), "_", ""), strings.ReplaceAll(column, "_", "")) {
			return i
		}
	}
	return -1
}

func snake(name string) string {
	var b strings.Builder
	for i, c := range name {
		if unicode.IsUpper(c) && i > 0 && !unicode.IsUpper(rune(name[i-1])) {
			b.WriteByte('_')
		}
		b.WriteRune(unicode.ToLower(c))
	}
	return b.String()
}

func checkRow(pass *analysis.Pass, at ast.Expr, q *engine.Query, r types.Type) {
	if isNoRows(r) {
		if q.ReturnsRows {
			pass.Reportf(at.Pos(), "[column-count-mismatch] query returns %d columns, but its row type is sqlty.NoRows", len(q.Columns))
		}
		return
	}
	st, ok := r.Underlying().(*types.Struct)
	if !ok {
		return
	}
	if !q.ReturnsRows {
		pass.Reportf(at.Pos(), "[column-count-mismatch] statement returns no rows: use sqlty.NoRows for %s", typeName(r))
		return
	}
	var fields []*types.Var
	var tags []string
	for i := range st.NumFields() {
		f := st.Field(i)
		tag := reflectTag(st.Tag(i))
		if !f.Exported() || tag == "-" {
			continue
		}
		fields, tags = append(fields, f), append(tags, tag)
	}
	used := make([]bool, len(fields))
	for _, c := range q.Columns {
		i := fieldFor(fields, tags, c.Name)
		if i < 0 {
			pass.Reportf(at.Pos(), "[column-name-mismatch] column `%s` has no field in %s", c.Name, typeName(r))
			continue
		}
		used[i] = true
		f := fields[i]
		base, canNull := nullable(f.Type())
		if c.Nullable != nil && *c.Nullable && !canNull {
			pass.Reportf(f.Pos(), "[nullable-mismatch] column `%s` can be NULL, but %s.%s is %s: use *%s", c.Name, typeName(r), f.Name(), typeName(f.Type()), typeName(f.Type()))
		}
		if c.Nullable != nil && !*c.Nullable && canNull {
			if _, ptr := f.Type().(*types.Pointer); ptr {
				pass.Reportf(f.Pos(), "[redundant-optional] column `%s` is never NULL: %s.%s can be %s", c.Name, typeName(r), f.Name(), typeName(base))
			}
		}
		if c.SQLType != nil {
			if ok, want := accepts(base, *c.SQLType); !ok {
				pass.Reportf(f.Pos(), "[column-type-mismatch] column `%s` is %s, but %s.%s is %s: use %s", c.Name, *c.SQLType, typeName(r), f.Name(), typeName(base), strings.Join(want, " or "))
			}
		}
	}
	for i, f := range fields {
		if !used[i] {
			name := tags[i]
			if name == "" {
				name = snake(f.Name())
			}
			pass.Reportf(f.Pos(), "[column-name-mismatch] %s.%s matches no column of the query (looked for `%s`)", typeName(r), f.Name(), name)
		}
	}
}

func reflectTag(tag string) string {
	for _, part := range strings.Fields(tag) {
		if v, ok := strings.CutPrefix(part, `db:"`); ok {
			return strings.SplitN(strings.TrimSuffix(v, `"`), ",", 2)[0]
		}
	}
	return ""
}

func params(p types.Type) (*types.Tuple, bool) {
	sig, ok := p.Underlying().(*types.Signature)
	if !ok {
		return nil, false
	}
	return sig.Params(), true
}

func checkParams(pass *analysis.Pass, at ast.Expr, q *engine.Query, p types.Type) {
	tuple, ok := params(p)
	if !ok {
		pass.Reportf(at.Pos(), "[params-type-mismatch] P of sqlty.SQL is %s, not a func type such as func(id int64)", typeName(p))
		return
	}
	count := 0
	for _, qp := range q.Params {
		count = max(count, qp.Index)
	}
	if tuple.Len() != count {
		pass.Reportf(at.Pos(), "[param-count-mismatch] query takes %d parameters, but P %s has %d", count, typeName(p), tuple.Len())
		return
	}
	for _, qp := range q.Params {
		v := tuple.At(qp.Index - 1)
		base, _ := nullable(v.Type())
		if qp.SQLType != nil {
			if ok, want := accepts(base, *qp.SQLType); !ok {
				pass.Reportf(at.Pos(), "[param-type-mismatch] parameter $%d is %s, but `%s` in P is %s: use %s", qp.Index, *qp.SQLType, v.Name(), typeName(v.Type()), strings.Join(want, " or "))
			}
		}
	}
}

// checkCall compares the arguments given to a pgxq helper with the query's P.
func checkCall(pass *analysis.Pass, call *ast.CallExpr) {
	fn, ok := callee(pass, call).(*types.Func)
	if !ok || fn.Pkg() == nil || fn.Pkg().Path() != pgxqPath || call.Ellipsis.IsValid() {
		return
	}
	for i, arg := range call.Args {
		_, p, ok := sqlArgs(pass.TypesInfo.TypeOf(arg))
		if !ok {
			continue
		}
		tuple, ok := params(p)
		if !ok {
			return
		}
		args := call.Args[i+1:]
		if len(args) != tuple.Len() {
			pass.Reportf(call.Pos(), "[param-count-mismatch] %s takes %d arguments, %d given", typeName(p), tuple.Len(), len(args))
			return
		}
		for j, a := range args {
			if t := pass.TypesInfo.TypeOf(a); t != nil && !types.AssignableTo(t, tuple.At(j).Type()) {
				pass.Reportf(a.Pos(), "[param-type-mismatch] argument `%s` is %s, but %s expects %s", tuple.At(j).Name(), typeName(t), typeName(p), typeName(tuple.At(j).Type()))
			}
		}
		return
	}
}

func callee(pass *analysis.Pass, call *ast.CallExpr) types.Object {
	fun := ast.Unparen(call.Fun)
	if ix, ok := fun.(*ast.IndexExpr); ok {
		fun = ix.X
	}
	if ix, ok := fun.(*ast.IndexListExpr); ok {
		fun = ix.X
	}
	switch f := fun.(type) {
	case *ast.Ident:
		return pass.TypesInfo.Uses[f]
	case *ast.SelectorExpr:
		return pass.TypesInfo.Uses[f.Sel]
	}
	return nil
}
