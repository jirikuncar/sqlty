// Package analyzer checks sqlty.SQL[R, P] queries against the schema with the sqlty engine.
package analyzer

import (
	"fmt"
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
	for d := dir; filepath.Dir(d) != d; d = filepath.Dir(d) {
		if _, err := os.Stat(filepath.Join(d, "go.mod")); err == nil {
			root = d
			break
		}
	}
	open, _ := projects.LoadOrStore(root, sync.OnceValue(func() *engine.Project { return engine.Open(root) }))
	return open.(func() *engine.Project)()
}

// SQLArgs returns R and P when t is sqlty.SQL[R, P].
func SQLArgs(t types.Type) (r, p types.Type, ok bool) {
	n, isNamed := types.Unalias(t).(*types.Named)
	if !isNamed || n.Obj().Name() != "SQL" || n.Obj().Pkg() == nil || n.Obj().Pkg().Path() != sqltyPath || n.TypeArgs().Len() != 2 {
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
			switch e := node.(type) {
			case *ast.Ident, *ast.SelectorExpr:
				return true
			case *ast.CallExpr:
				checkCall(pass, e)
				if isConversion(pass, e) && pass.TypesInfo.Types[e].Value == nil {
					report(pass, e.Args[0].Pos(), "dynamic-query", "query is not a constant string, so it is not checked")
				}
			}
			e, ok := node.(ast.Expr)
			if !ok {
				return true
			}
			tv := pass.TypesInfo.Types[e]
			r, p, ok := SQLArgs(tv.Type)
			if !ok || tv.Value == nil {
				return true
			}
			lit := e
			if call, ok := e.(*ast.CallExpr); ok && isConversion(pass, call) {
				lit = call.Args[0]
			}
			checkQuery(pass, lit, constant.StringVal(tv.Value), r, p)
			return false
		})
	}
	return nil, nil
}

// isConversion tells whether call is sqlty.SQL[R, P](query).
func isConversion(pass *analysis.Pass, call *ast.CallExpr) bool {
	tv := pass.TypesInfo.Types[call.Fun]
	_, _, ok := SQLArgs(tv.Type)
	return tv.IsType() && ok
}

// report reports a finding of rule at pos, unless the rules of its file ignore it.
func report(pass *analysis.Pass, pos token.Pos, rule, format string, args ...any) {
	if severities(pass, pos)[rule] == "ignore" {
		return
	}
	pass.Report(analysis.Diagnostic{Pos: pos, Category: rule, Message: oneLine.Replace("[" + rule + "] " + fmt.Sprintf(format, args...))})
}

// oneLine keeps a finding on one output line, where SQL text cannot start a workflow command.
var oneLine = strings.NewReplacer("\r", `\r`, "\n", `\n`)

var severitiesOf sync.Map

// severities are the severities of the rules in the settings of the file at pos, read once;
// what the configuration could not read is reported at pos, and nil when it could not be read.
func severities(pass *analysis.Pass, pos token.Pos) map[string]string {
	file := pass.Fset.Position(pos).Filename
	read, _ := severitiesOf.LoadOrStore(file, sync.OnceValue(func() map[string]string {
		s, warnings, err := projectFor(filepath.Dir(file)).Severities(file)
		if err != nil {
			pass.Report(analysis.Diagnostic{Pos: pos, Category: "internal-error", Message: oneLine.Replace("[internal-error] " + err.Error())})
		}
		warn(pass, pos, warnings)
		return s
	}))
	return read.(func() map[string]string)()
}

// ask types sql, a query at pos, and reports what the configuration could not read.
func ask(pass *analysis.Pass, pos token.Pos, sql string) (*engine.Query, error) {
	file := pass.Fset.Position(pos).Filename
	q, err := projectFor(filepath.Dir(file)).Query(file, sql)
	if err == nil {
		warn(pass, pos, q.Warnings)
	}
	return q, err
}

func warn(pass *analysis.Pass, pos token.Pos, warnings []string) {
	for _, w := range warnings {
		pass.Reportf(pos, "sqlty: %s", oneLine.Replace(w))
	}
}

func checkQuery(pass *analysis.Pass, lit ast.Expr, sql string, r, p types.Type) {
	q, err := ask(pass, lit.Pos(), sql)
	if err != nil {
		if severities(pass, lit.Pos()) != nil {
			report(pass, lit.Pos(), "internal-error", "%v", err)
		}
		return
	}
	for _, d := range q.Diagnostics {
		report(pass, position(pass.Fset, lit, d.Start), d.Rule, "%s", d.Message)
	}
	if q.ReturnsRows && q.Columns == nil {
		return
	}
	if _, generic := r.(*types.TypeParam); !generic {
		checkRow(pass, lit, q, r)
	}
	if _, generic := p.(*types.TypeParam); !generic {
		checkParams(pass, lit, q, p)
	}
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
			out = append(out, fields(inner)...)
			continue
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
			report(pass, at.Pos(), "column-count-mismatch", "query returns %d columns, but its row type is sqlty.NoRows", len(q.Columns))
		}
		return
	}
	if !q.ReturnsRows {
		report(pass, at.Pos(), "column-count-mismatch", "statement returns no rows: use sqlty.NoRows for %s", typeName(r))
		return
	}
	st, ok := r.Underlying().(*types.Struct)
	if !ok {
		if len(q.Columns) != 1 {
			report(pass, at.Pos(), "column-count-mismatch", "query returns %d columns, but its row type %s is one value", len(q.Columns), typeName(r))
			return
		}
		checkField(pass, at, q.Columns[0], "R", r)
		return
	}
	if slices.ContainsFunc(q.Columns, func(c engine.Column) bool { return c.Name == "*" }) {
		return
	}
	scanned := make([]*types.Var, len(q.Columns))
	for _, f := range fields(st) {
		i := columnFor(q.Columns, f)
		if i < 0 {
			report(pass, at.Pos(), "column-name-mismatch", "%s.%s matches no column of the query (looked for `%s`)", typeName(r), f.v.Name(), f.wanted())
			continue
		}
		if prev := scanned[i]; prev != nil {
			report(pass, at.Pos(), "column-name-mismatch", "%s.%s is never scanned: %s, after it, also matches column `%s`", typeName(r), prev.Name(), f.v.Name(), q.Columns[i].Name)
		}
		scanned[i] = f.v
		checkField(pass, at, q.Columns[i], typeName(r)+"."+f.v.Name(), f.v.Type())
	}
	for i, c := range q.Columns {
		if scanned[i] == nil {
			report(pass, at.Pos(), "column-name-mismatch", "column `%s` has no field in %s", c.Name, typeName(r))
		}
	}
}

// checkField checks the Go type t, named name, that column c is scanned into.
func checkField(pass *analysis.Pass, at ast.Expr, c engine.Column, name string, t types.Type) {
	base, canNull := nullable(t)
	if c.Nullable != nil && *c.Nullable && !canNull {
		report(pass, at.Pos(), "nullable-mismatch", "column `%s` can be NULL, but %s is %s: use *%s", c.Name, name, typeName(t), typeName(t))
	}
	if _, ptr := t.(*types.Pointer); ptr && c.Nullable != nil && !*c.Nullable {
		report(pass, at.Pos(), "redundant-optional", "column `%s` is never NULL: %s can be %s", c.Name, name, typeName(base))
	}
	if want := columnTypes(c); want != nil && !accepts(base, want, scans) {
		report(pass, at.Pos(), "column-type-mismatch", "column `%s` is %s, but %s is %s: use %s", c.Name, *c.SQLType, name, typeName(base), strings.Join(want, " or "))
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
		report(pass, at.Pos(), "params-type-mismatch", "P of sqlty.SQL is %s, not a func type such as func(id int64)", typeName(p))
		return
	}
	count := 0
	for _, qp := range q.Params {
		count = max(count, qp.Index)
	}
	if tuple.Len() != count {
		report(pass, at.Pos(), "param-count-mismatch", "query takes %d parameters, but P %s has %d", count, typeName(p), tuple.Len())
		return
	}
	for _, qp := range q.Params {
		v := tuple.At(qp.Index - 1)
		base, _ := nullable(v.Type())
		if want := columnTypes(engine.Column{SQLType: qp.SQLType}); want != nil && !accepts(base, want, encodes) {
			report(pass, at.Pos(), "param-type-mismatch", "parameter $%d is %s, but `%s` in P is %s: use %s", qp.Index, *qp.SQLType, v.Name(), typeName(v.Type()), strings.Join(want, " or "))
		}
	}
}

// takesQuery tells whether fn takes a query, then its arguments: the pgxq helpers, and
// pgx's own Query, QueryRow, Exec and Batch.Queue given string(q).
func takesQuery(fn *types.Func) bool {
	switch fn.Pkg().Path() {
	case pgxqPath:
		return true
	case "github.com/jackc/pgx/v5", "github.com/jackc/pgx/v5/pgxpool":
		return slices.Contains([]string{"Query", "QueryRow", "Exec", "Queue"}, fn.Name())
	}
	return false
}

// checkCall compares the arguments given after a query with the query's P.
func checkCall(pass *analysis.Pass, call *ast.CallExpr) {
	fn, ok := callee(pass, call).(*types.Func)
	if !ok || fn.Pkg() == nil || !takesQuery(fn) || call.Ellipsis.IsValid() {
		return
	}
	for i, arg := range call.Args {
		p, ok := queryParams(pass, arg)
		if !ok {
			continue
		}
		tuple, ok := params(p)
		args := call.Args[i+1:]
		if !ok || slices.ContainsFunc(args, func(a ast.Expr) bool { return isOption(pass.TypesInfo.TypeOf(a)) }) {
			return
		}
		if len(args) != tuple.Len() {
			report(pass, call.Pos(), "param-count-mismatch", "%s takes %d arguments, %d given", typeName(p), tuple.Len(), len(args))
			return
		}
		for j, a := range args {
			if t := pass.TypesInfo.TypeOf(a); !fits(pass, a, tuple.At(j).Type()) {
				report(pass, a.Pos(), "param-type-mismatch", "argument `%s` is %s, but %s expects %s", tuple.At(j).Name(), typeName(t), typeName(p), typeName(tuple.At(j).Type()))
			}
		}
		return
	}
}

// queryParams is P of arg, a sqlty.SQL[R, P] or its conversion string(q).
func queryParams(pass *analysis.Pass, arg ast.Expr) (types.Type, bool) {
	if call, ok := ast.Unparen(arg).(*ast.CallExpr); ok && len(call.Args) == 1 && pass.TypesInfo.Types[call.Fun].IsType() {
		arg = call.Args[0]
	}
	_, p, ok := SQLArgs(pass.TypesInfo.TypeOf(arg))
	return p, ok
}

// isOption tells whether t is one of the pgx types a query's arguments may start with to
// change how it runs, such as pgx.QueryExecModeSimpleProtocol or pgx.NamedArgs.
func isOption(t types.Type) bool {
	n, ok := types.Unalias(t).(*types.Named)
	return ok && n.Obj().Pkg() != nil && n.Obj().Pkg().Path() == "github.com/jackc/pgx/v5"
}

// fits tells whether arg can be passed as a parameter of type want: a basic type of the same
// kind, of any size, as pgx encodes it. An untyped constant reaches the helper's ...any as
// its default type, so the kind of its value is compared instead.
func fits(pass *analysis.Pass, arg ast.Expr, want types.Type) bool {
	tv := pass.TypesInfo.Types[arg]
	basic, isBasic := want.Underlying().(*types.Basic)
	if !isBasic {
		return types.AssignableTo(tv.Type, want)
	}
	if tv.Value == nil || !untyped(pass, arg) {
		got, ok := tv.Type.Underlying().(*types.Basic)
		return ok && got.Info()&kinds == basic.Info()&kinds
	}
	return basic.Info()&constantFits[tv.Value.Kind()] != 0
}

// kinds are the basic kinds a value of one converts to another of, as pgx encodes them.
const kinds = types.IsBoolean | types.IsInteger | types.IsFloat | types.IsComplex | types.IsString

// constantFits are the basic types an untyped constant of each kind converts to.
var constantFits = map[constant.Kind]types.BasicInfo{
	constant.Bool:    types.IsBoolean,
	constant.String:  types.IsString,
	constant.Int:     types.IsNumeric,
	constant.Float:   types.IsFloat | types.IsComplex,
	constant.Complex: types.IsComplex,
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
		b, ok := object(pass, e).Type().(*types.Basic)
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
