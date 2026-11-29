// Package analyzer checks sqlty.SQL[R, P] queries against the schema with the sqlty engine.
package analyzer

import (
	"go/ast"
	"go/constant"
	"go/token"
	"go/types"
	"os"
	"path/filepath"
	"reflect"
	"slices"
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
	for _, d := range q.Diagnostics {
		pass.Reportf(position(pass.Fset, lit, d.Start), "[%s] %s", d.Rule, d.Message)
	}
	if q.ReturnsRows && q.Columns == nil {
		return
	}
	checkRow(pass, lit, q, r)
	checkParams(pass, lit, q, p)
}

// position is where byte offset of the query's value lies in a raw string; elsewhere the
// literal itself. It counts lines, as the value of a raw string has no carriage returns.
func position(fset *token.FileSet, lit ast.Expr, offset int) token.Pos {
	b, ok := lit.(*ast.BasicLit)
	if !ok || !strings.HasPrefix(b.Value, "`") {
		return lit.Pos()
	}
	value := b.Value[1:min(1+offset, len(b.Value))]
	newline := strings.LastIndexByte(value, '\n')
	if newline < 0 {
		return b.Pos() + 1 + token.Pos(len(value))
	}
	file := fset.File(b.Pos())
	line := file.Line(b.Pos()) + strings.Count(value, "\n")
	return file.LineStart(line) + token.Pos(len(value)-newline-1)
}

// field is a struct field pgx.RowToStructByName scans into.
type field struct {
	v      *types.Var
	column string
	tagged bool
}

// wanted is the column name f matches, as a query would spell it.
func (f field) wanted() string {
	if f.tagged {
		return f.column
	}
	var b strings.Builder
	for i, c := range f.column {
		if unicode.IsUpper(c) && i > 0 && !unicode.IsUpper(rune(f.column[i-1])) {
			b.WriteByte('_')
		}
		b.WriteRune(unicode.ToLower(c))
	}
	return b.String()
}

// fields flattens st as pgx does: embedded structs inline, unexported and `db:"-"` fields skipped.
func fields(st *types.Struct) []field {
	var out []field
	for i := range st.NumFields() {
		f := st.Field(i)
		if inner, ok := f.Type().Underlying().(*types.Struct); ok && f.Embedded() {
			if _, ptr := f.Type().(*types.Pointer); !ptr {
				out = append(out, fields(inner)...)
				continue
			}
		}
		if !f.Exported() {
			continue
		}
		tag, tagged := reflect.StructTag(st.Tag(i)).Lookup("db")
		tag, _, _ = strings.Cut(tag, ",")
		if tag == "-" {
			continue
		}
		if !tagged {
			tag = f.Name()
		}
		out = append(out, field{f, tag, tagged})
	}
	return out
}

// columnFor is the column pgx scans into f: a db tag by exact name first, then any name
// ignoring case, and ignoring underscores for an untagged field.
func columnFor(columns []engine.Column, f field) int {
	normal := func(s string) string { return s }
	if !f.tagged {
		normal = func(s string) string { return strings.ReplaceAll(s, "_", "") }
	} else if i := slices.IndexFunc(columns, func(c engine.Column) bool { return c.Name == f.column }); i >= 0 {
		return i
	}
	return slices.IndexFunc(columns, func(c engine.Column) bool { return strings.EqualFold(normal(c.Name), normal(f.column)) })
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
	if slices.ContainsFunc(q.Columns, func(c engine.Column) bool { return c.Name == "*" }) {
		return
	}
	used := make([]bool, len(q.Columns))
	for _, f := range fields(st) {
		i := columnFor(q.Columns, f)
		if i < 0 {
			pass.Reportf(at.Pos(), "[column-name-mismatch] %s.%s matches no column of the query (looked for `%s`)", typeName(r), f.v.Name(), f.wanted())
			continue
		}
		used[i] = true
		checkField(pass, at, q.Columns[i], r, f.v)
	}
	for i, c := range q.Columns {
		if !used[i] {
			pass.Reportf(at.Pos(), "[column-name-mismatch] column `%s` has no field in %s", c.Name, typeName(r))
		}
	}
}

func checkField(pass *analysis.Pass, at ast.Expr, c engine.Column, r types.Type, f *types.Var) {
	base, canNull := nullable(f.Type())
	if c.Nullable != nil && *c.Nullable && !canNull {
		pass.Reportf(at.Pos(), "[nullable-mismatch] column `%s` can be NULL, but %s.%s is %s: use *%s", c.Name, typeName(r), f.Name(), typeName(f.Type()), typeName(f.Type()))
	}
	if _, ptr := f.Type().(*types.Pointer); ptr && c.Nullable != nil && !*c.Nullable {
		pass.Reportf(at.Pos(), "[redundant-optional] column `%s` is never NULL: %s.%s can be %s", c.Name, typeName(r), f.Name(), typeName(base))
	}
	if c.SQLType != nil {
		if ok, want := accepts(base, *c.SQLType); !ok {
			pass.Reportf(at.Pos(), "[column-type-mismatch] column `%s` is %s, but %s.%s is %s: use %s", c.Name, *c.SQLType, typeName(r), f.Name(), typeName(base), strings.Join(want, " or "))
		}
	}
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
			if t := pass.TypesInfo.TypeOf(a); t != nil && !fits(pass, a, tuple.At(j).Type()) {
				pass.Reportf(a.Pos(), "[param-type-mismatch] argument `%s` is %s, but %s expects %s", tuple.At(j).Name(), typeName(t), typeName(p), typeName(tuple.At(j).Type()))
			}
		}
		return
	}
}

// fits tells whether arg can be passed as a parameter of type want. An untyped constant
// reaches the helper's ...any as its default type, so its kind is compared instead.
func fits(pass *analysis.Pass, arg ast.Expr, want types.Type) bool {
	tv := pass.TypesInfo.Types[arg]
	basic, isBasic := want.Underlying().(*types.Basic)
	if tv.Value == nil || !isBasic || !untyped(pass, arg) {
		return types.AssignableTo(tv.Type, want)
	}
	info := basic.Info()
	switch tv.Value.Kind() {
	case constant.Int:
		return info&types.IsNumeric != 0
	case constant.Float:
		return info&(types.IsFloat|types.IsComplex) != 0
	case constant.String:
		return info&types.IsString != 0
	case constant.Bool:
		return info&types.IsBoolean != 0
	}
	return types.AssignableTo(tv.Type, want)
}

// untyped tells whether arg is a constant expression without a type of its own.
func untyped(pass *analysis.Pass, arg ast.Expr) bool {
	switch e := ast.Unparen(arg).(type) {
	case *ast.BasicLit:
		return true
	case *ast.UnaryExpr:
		return untyped(pass, e.X)
	case *ast.BinaryExpr:
		return untyped(pass, e.X) && untyped(pass, e.Y)
	case *ast.Ident, *ast.SelectorExpr:
		c, ok := object(pass, e).(*types.Const)
		if !ok {
			return false
		}
		b, ok := c.Type().(*types.Basic)
		return ok && b.Info()&types.IsUntyped != 0
	}
	return false
}

func callee(pass *analysis.Pass, call *ast.CallExpr) types.Object {
	fun := ast.Unparen(call.Fun)
	if ix, ok := fun.(*ast.IndexExpr); ok {
		fun = ix.X
	}
	if ix, ok := fun.(*ast.IndexListExpr); ok {
		fun = ix.X
	}
	return object(pass, fun)
}

func object(pass *analysis.Pass, e ast.Expr) types.Object {
	switch e := e.(type) {
	case *ast.Ident:
		return pass.TypesInfo.Uses[e]
	case *ast.SelectorExpr:
		return pass.TypesInfo.Uses[e.Sel]
	}
	return nil
}
