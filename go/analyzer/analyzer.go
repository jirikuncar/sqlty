// Package analyzer checks sqlty.SQL[R, P] queries, and constant queries of driver calls,
// against the schema with the sqlty engine.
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
	"strconv"
	"strings"
	"sync"

	"golang.org/x/tools/go/analysis"
	"golang.org/x/tools/go/types/typeutil"

	"github.com/jirikuncar/sqlty/go/engine"
)

const sqltyPath = "github.com/jirikuncar/sqlty/go"

// Analyzer reports sqlty.SQL queries whose row type R or parameters P do not fit the query,
// and constant queries of driver calls that do not fit the schema or the call's arguments.
var Analyzer = &analysis.Analyzer{
	Name: "sqlty",
	Doc:  "check sqlty.SQL[R, P] queries and constant driver-call queries against the schema of sqlty.toml or pyproject.toml [tool.sqlty]",
	Run:  run,

	FactTypes: []analysis.Fact{new(queryFact)},
}

type queryFact struct{ SQL string }

func (*queryFact) AFact() { return }

func (f *queryFact) String() string { return f.SQL }

var projects sync.Map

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

func SQLArgs(t types.Type) (r, p types.Type, ok bool) {
	n, isNamed := types.Unalias(t).(*types.Named)
	if !isNamed || n.Obj().Name() != "SQL" || n.Obj().Pkg() == nil || n.Obj().Pkg().Path() != sqltyPath {
		return nil, nil, false
	}
	args := n.TypeArgs()
	return args.At(0), args.At(1), true
}

func isSQL(t types.Type) bool {
	_, _, ok := SQLArgs(t)
	return ok
}

func isNoRows(t types.Type) bool {
	n, ok := types.Unalias(t).(*types.Named)
	return ok && n.Obj().Name() == "NoRows" && n.Obj().Pkg() != nil && n.Obj().Pkg().Path() == sqltyPath
}

type scope struct {
	pass     *analysis.Pass
	scans    map[*types.Var]map[bool]bool
	fixed    map[token.Pos]*types.Var
	decls    map[token.Pos]decl
	read     map[types.Object]bool
	exposed  map[*types.TypeName]bool
	writes   map[*types.Var][]write
	held     map[*types.Var]*query
	reported map[token.Pos]bool
	names    map[*engine.Driver]*settings
	queries  map[types.Object]string
	helpers  func() helpers
}

type helpers struct {
	params    map[string]string
	forwarded map[types.Object]bool
}

type decl struct {
	field *ast.Field
	owner *types.TypeName
}

func run(outer *analysis.Pass) (any, error) {
	var found []analysis.Diagnostic
	pass := *outer
	pass.Report = func(d analysis.Diagnostic) { found = append(found, d) }
	s := &scope{pass: &pass, scans: map[*types.Var]map[bool]bool{}, fixed: map[token.Pos]*types.Var{}, writes: map[*types.Var][]write{}, held: map[*types.Var]*query{}, reported: map[token.Pos]bool{}, names: map[*engine.Driver]*settings{}, queries: map[types.Object]string{}}
	s.helpers = sync.OnceValue(func() helpers { return configuredHelpers(&pass) })
	s.collectWrites()
	inspect(s)
	for _, d := range suppress(&pass, found) {
		if fieldFixed(d) && len(s.scans[s.fixed[d.SuggestedFixes[0].TextEdits[0].Pos]]) > 1 {
			d.SuggestedFixes = nil
		}
		outer.Report(d)
	}
	return nil, nil
}

func suppress(pass *analysis.Pass, found []analysis.Diagnostic) []analysis.Diagnostic {
	var kept []analysis.Diagnostic
	for _, f := range pass.Files {
		file := pass.Fset.Position(f.Pos()).Filename
		var comments []engine.Comment
		var at []*ast.Comment
		for _, group := range f.Comments {
			for _, c := range group.List {
				if strings.Contains(c.Text, "sqlty:") {
					comments = append(comments, engine.Comment{Line: pass.Fset.Position(c.Pos()).Line, Text: c.Text})
					at = append(at, c)
				}
			}
		}
		var own []analysis.Diagnostic
		for _, d := range found {
			if pass.Fset.Position(d.Pos).Filename == file {
				own = append(own, d)
			}
		}
		if len(comments) == 0 {
			kept = append(kept, own...)
			continue
		}
		lines := []engine.Found{}
		for _, d := range own {
			lines = append(lines, engine.Found{Line: pass.Fset.Position(closing(f, d.Pos)).Line, Rule: d.Category})
		}
		s, err := projectFor(filepath.Dir(file)).Suppress(file, comments, lines)
		if err != nil {
			kept = append(kept, own...)
			kept = append(kept, analysis.Diagnostic{Pos: at[0].Pos(), Category: "internal-error", Message: oneLine.Replace("[internal-error] " + err.Error())})
			continue
		}
		for _, i := range s.Kept {
			kept = append(kept, own[i])
		}
		for _, u := range s.Unused {
			c := at[u.Comment]
			kept = append(kept, analysis.Diagnostic{Pos: c.Pos(), End: c.End(), Category: "unused-ignore", Message: oneLine.Replace("[unused-ignore] " + u.Message)})
		}
	}
	return kept
}

func closing(f *ast.File, pos token.Pos) token.Pos {
	end := pos
	ast.Inspect(f, func(n ast.Node) bool {
		if lit, ok := n.(*ast.BasicLit); ok && lit.Pos() <= pos && pos < lit.End() {
			end = lit.End()
		}
		return n != nil && n.Pos() <= pos && pos < n.End()
	})
	return end
}

func fieldFixed(d analysis.Diagnostic) bool {
	return len(d.SuggestedFixes) > 0 && (d.Category == "nullable-mismatch" || d.Category == "redundant-optional")
}

func (s *scope) scanned(v *types.Var, nullable bool) {
	if s.scans[v] == nil {
		s.scans[v] = map[bool]bool{}
	}
	s.scans[v][nullable] = true
}

func (s *scope) declared(at ast.Expr, v *types.Var) ast.Expr {
	if s.pass.Fset.File(v.Pos()) != s.pass.Fset.File(at.Pos()) {
		return nil
	}
	if s.decls == nil {
		s.index()
	}
	d, ok := s.decls[v.Pos()]
	if !ok || s.read[v] || s.exposed[d.owner] {
		return nil
	}
	s.fixed[d.field.Type.Pos()] = v
	return d.field.Type
}

func (s *scope) index() {
	s.decls, s.read, s.exposed = map[token.Pos]decl{}, map[types.Object]bool{}, map[*types.TypeName]bool{}
	info := s.pass.TypesInfo
	rows := map[*ast.Ident]bool{}
	for _, file := range s.pass.Files {
		ast.Inspect(file, func(node ast.Node) bool {
			switch n := node.(type) {
			case *ast.TypeSpec:
				if st, ok := n.Type.(*ast.StructType); ok {
					for _, f := range st.Fields.List {
						if len(f.Names) == 1 {
							s.decls[f.Names[0].Pos()] = decl{f, info.Defs[n.Name].(*types.TypeName)}
						}
					}
				}
			case *ast.IndexListExpr:
				if _, _, ok := SQLArgs(info.TypeOf(n)); ok {
					if id, ok := n.Indices[0].(*ast.Ident); ok {
						rows[id] = true
					}
				}
			}
			return true
		})
	}
	for id, obj := range info.Uses {
		s.read[obj] = true
		if tn, ok := obj.(*types.TypeName); ok && !rows[id] {
			s.exposed[tn] = true
		}
	}
	if s.pass.Pkg.Name() == "main" {
		return
	}
	seen := map[types.Type]bool{}
	for _, name := range s.pass.Pkg.Scope().Names() {
		if obj := s.pass.Pkg.Scope().Lookup(name); obj.Exported() {
			s.expose(obj.Type(), seen)
		}
	}
}

func (s *scope) expose(t types.Type, seen map[types.Type]bool) {
	if seen[t] {
		return
	}
	seen[t] = true
	switch t := types.Unalias(t).(type) {
	case *types.Named:
		for arg := range t.TypeArgs().Types() {
			s.expose(arg, seen)
		}
		if t.Obj().Pkg() != s.pass.Pkg {
			return
		}
		s.exposed[t.Obj()] = true
		s.expose(t.Underlying(), seen)
		for m := range t.Methods() {
			if m.Exported() {
				s.expose(m.Type(), seen)
			}
		}
	case *types.Pointer:
		s.expose(t.Elem(), seen)
	case *types.Slice:
		s.expose(t.Elem(), seen)
	case *types.Array:
		s.expose(t.Elem(), seen)
	case *types.Chan:
		s.expose(t.Elem(), seen)
	case *types.Map:
		s.expose(t.Key(), seen)
		s.expose(t.Elem(), seen)
	case *types.Signature:
		s.expose(t.Params(), seen)
		s.expose(t.Results(), seen)
	case *types.Tuple:
		for v := range t.Variables() {
			s.expose(v.Type(), seen)
		}
	case *types.Struct:
		for f := range t.Fields() {
			if f.Exported() {
				s.expose(f.Type(), seen)
			}
		}
	case *types.Interface:
		for m := range t.Methods() {
			if m.Exported() {
				s.expose(m.Type(), seen)
			}
		}
	}
}

func inspect(s *scope) {
	pass := s.pass
	for _, file := range pass.Files {
		ast.Inspect(file, func(node ast.Node) bool {
			switch e := node.(type) {
			case *ast.Ident, *ast.SelectorExpr:
				return true
			case *ast.CallExpr:
				checkCall(s, e)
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
			checkQuery(s, lit, constant.StringVal(tv.Value), r, p)
			return false
		})
	}
}

func isConversion(pass *analysis.Pass, call *ast.CallExpr) bool {
	tv := pass.TypesInfo.Types[call.Fun]
	_, _, ok := SQLArgs(tv.Type)
	return tv.IsType() && ok
}

func report(pass *analysis.Pass, pos token.Pos, rule, format string, args ...any) {
	reportFixed(pass, pos, rule, nil, fmt.Sprintf(format, args...))
}

func reportFixed(pass *analysis.Pass, pos token.Pos, rule string, fixes []analysis.SuggestedFix, message string) {
	if severities(pass, pos)[rule] == "ignore" {
		return
	}
	pass.Report(analysis.Diagnostic{Pos: pos, Category: rule, Message: oneLine.Replace("[" + rule + "] " + message), SuggestedFixes: fixes})
}

func replaced(message string, pos, end token.Pos, text string) []analysis.SuggestedFix {
	return []analysis.SuggestedFix{{Message: message, TextEdits: []analysis.TextEdit{{Pos: pos, End: end, NewText: []byte(text)}}}}
}

var oneLine = strings.NewReplacer("\r", `\r`, "\n", `\n`)

var severitiesOf sync.Map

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

func ask(pass *analysis.Pass, pos token.Pos, sql string, declared engine.Declared) (*engine.Query, error) {
	file := pass.Fset.Position(pos).Filename
	q, err := projectFor(filepath.Dir(file)).Query(file, sql, declared)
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

func checkQuery(s *scope, lit ast.Expr, sql string, r, p types.Type) {
	pass := s.pass
	var declared engine.Declared
	var vars []*types.Var
	if _, generic := r.(*types.TypeParam); !generic {
		declared.Row, vars = s.describeRow(lit, r)
	}
	if _, generic := p.(*types.TypeParam); !generic {
		declared.Signature, _ = describeSignature(p)
	}
	q := askAt(pass, lit, sql, declared, true)
	if q == nil {
		return
	}
	for _, f := range q.Scanned {
		s.scanned(vars[f.Field], f.Nullable)
	}
	reportJudged(pass, lit.Pos(), q.Judged)
}

func askAt(pass *analysis.Pass, lit ast.Expr, sql string, declared engine.Declared, reports bool) *engine.Query {
	q, err := ask(pass, lit.Pos(), sql, declared)
	switch {
	case err != nil && reports && severities(pass, lit.Pos()) != nil:
		report(pass, lit.Pos(), "internal-error", "%v", err)
	case err == nil && reports:
		for _, d := range q.Diagnostics {
			reportFixed(pass, position(pass.Fset, lit, d.Start), d.Rule, sqlFixes(lit, sql, d.Fix), d.Message)
		}
	}
	return q
}

func reportJudged(pass *analysis.Pass, pos token.Pos, judged []engine.Judged) {
	for _, j := range judged {
		at := pos
		if j.At != nil {
			at = token.Pos(*j.At)
		}
		var fixes []analysis.SuggestedFix
		for _, e := range j.Fix {
			fixes = append(fixes, replaced(e.Title, token.Pos(e.Start), token.Pos(e.End), e.Replacement)...)
		}
		reportFixed(pass, at, j.Rule, fixes, j.Message)
	}
}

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

func sqlFixes(lit ast.Expr, sql string, edits []engine.Edit) []analysis.SuggestedFix {
	b, ok := lit.(*ast.BasicLit)
	if !ok || b.Value[1:len(b.Value)-1] != sql {
		return nil
	}
	var fixes []analysis.SuggestedFix
	for _, e := range edits {
		quote := b.Value[:1]
		if text, err := strconv.Unquote(quote + e.Replacement + quote); err == nil && text == e.Replacement {
			start := b.Pos() + 1
			fixes = append(fixes, replaced(fmt.Sprintf("Replace with `%s`", text), start+token.Pos(e.Start), start+token.Pos(e.End), text)...)
		}
	}
	return fixes
}

type field struct {
	v      *types.Var
	column string
	tagged bool
}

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

func (s *scope) describeRow(at ast.Expr, r types.Type) (*engine.Row, []*types.Var) {
	row := &engine.Row{Name: typeName(r), None: isNoRows(r)}
	reached := &described{}
	st, ok := r.Underlying().(*types.Struct)
	if row.None || !ok || scansWhole(r) {
		value := reached.describe(r)
		value.Name = "R"
		row.Value, row.Structs = &value, reached.structs
		return row, nil
	}
	var vars []*types.Var
	for _, f := range fields(st) {
		field := reached.describe(f.v.Type())
		field.Name, field.Column, field.Tagged = f.v.Name(), f.column, f.tagged
		if typ := s.declared(at, f.v); typ != nil {
			pos := int(typ.Pos())
			field.At = &pos
			if star, ok := typ.(*ast.StarExpr); ok {
				field.Star = &[2]int{int(star.Star), int(star.X.Pos())}
			}
		}
		row.Fields = append(row.Fields, field)
		vars = append(vars, f.v)
	}
	row.Structs = reached.structs
	return row, vars
}

type described struct {
	structs [][]engine.Type
	at      typeutil.Map
}

func (d *described) describe(t types.Type) engine.Type {
	out := shallow(t)
	base, _ := nullable(t)
	var seen []types.Type
	at := &out
	for {
		slice, ok := base.Underlying().(*types.Slice)
		if !ok || canonical(base) == "[]byte" || slices.ContainsFunc(seen, func(t types.Type) bool { return types.Identical(t, base) }) {
			break
		}
		seen = append(seen, base)
		elem, _ := nullable(slice.Elem())
		at.Elem = new(shallow(elem))
		base, at = elem, at.Elem
	}
	if st, ok := base.Underlying().(*types.Struct); ok && !at.Whole {
		at.Exported = new(d.exported(base, st))
	}
	return out
}

func (d *described) exported(t types.Type, st *types.Struct) int {
	if at, seen := d.at.At(t).(int); seen {
		return at
	}
	at := len(d.structs)
	d.at.Set(t, at)
	d.structs = append(d.structs, nil)
	exported := []engine.Type{}
	for f := range st.Fields() {
		if f.Exported() {
			field := d.describe(f.Type())
			field.Name = f.Name()
			exported = append(exported, field)
		}
	}
	d.structs[at] = exported
	return at
}

func shallow(t types.Type) engine.Type {
	base, canNull := nullable(t)
	_, pointer := t.(*types.Pointer)
	return engine.Type{
		Type:      typeName(t),
		Base:      typeName(base),
		Names:     []string{canonical(base), canonical(base.Underlying())},
		Full:      types.TypeString(types.Unalias(base), func(p *types.Package) string { return p.Path() }),
		Interface: types.IsInterface(base),
		Custom:    scans(base),
		Nullable:  canNull,
		Pointer:   pointer,
		Whole:     scansWhole(base),
	}
}

func describeSignature(p types.Type) (*engine.Signature, []types.Type) {
	signature := &engine.Signature{Name: typeName(p)}
	tuple, ok := params(p)
	if !ok {
		return signature, nil
	}
	signature.Params = []engine.Type{}
	var kinds []types.Type
	for v := range tuple.Variables() {
		param := shallow(v.Type())
		param.Name = v.Name()
		base, _ := nullable(v.Type())
		param.Custom = encodes(base)
		param.Kind = slices.IndexFunc(kinds, func(t types.Type) bool { return types.Identical(t, v.Type()) })
		if param.Kind < 0 {
			param.Kind = len(kinds)
			kinds = append(kinds, v.Type())
		}
		signature.Params = append(signature.Params, param)
	}
	return signature, kinds
}

func params(p types.Type) (*types.Tuple, bool) {
	sig, ok := p.Underlying().(*types.Signature)
	if !ok {
		return nil, false
	}
	return sig.Params(), true
}

func isStruct(t types.Type) bool {
	_, ok := t.Underlying().(*types.Struct)
	return ok
}

func plainQuery(s *scope, call *ast.CallExpr, fn *types.Func) (int, bool) {
	params := slices.Collect(s.pass.TypesInfo.TypeOf(call.Fun).(*types.Signature).Params().Variables())
	i := -1
	if takesQuery(fn) {
		i = slices.IndexFunc(params, func(v *types.Var) bool { return types.Identical(v.Type(), types.Typ[types.String]) })
	} else if h := s.helpers(); len(h.params) > 0 {
		if name, ok := h.params[goPath(fn.Origin())]; ok {
			i = slices.IndexFunc(params, func(v *types.Var) bool { return v.Name() == name && isString(v.Type()) })
		}
	}
	return i, i >= 0 && i < len(call.Args)
}

func configuredHelpers(pass *analysis.Pass) helpers {
	h := helpers{params: map[string]string{}, forwarded: map[types.Object]bool{}}
	file := pass.Fset.Position(pass.Files[0].Pos()).Filename
	for _, f := range projectFor(filepath.Dir(file)).Functions(file) {
		h.params[f.ImportPath] = f.QueryParam
	}
	if len(h.params) == 0 {
		return h
	}
	for _, f := range pass.Files {
		for _, d := range f.Decls {
			fn, ok := d.(*ast.FuncDecl)
			if !ok {
				continue
			}
			obj := pass.TypesInfo.Defs[fn.Name].(*types.Func)
			name, ok := h.params[goPath(obj)]
			for v := range obj.Signature().Params().Variables() {
				if ok && v.Name() == name {
					h.forwarded[v] = true
				}
			}
		}
	}
	return h
}

func goPath(fn *types.Func) string {
	recv := fn.Signature().Recv()
	if recv == nil {
		return fn.Pkg().Path() + "." + fn.Name()
	}
	t := recv.Type()
	if ptr, ok := t.(*types.Pointer); ok {
		t = ptr.Elem()
	}
	named, ok := types.Unalias(t).(*types.Named)
	if !ok {
		return ""
	}
	return fn.Pkg().Path() + "." + named.Obj().Name() + "." + fn.Name()
}

func isString(t types.Type) bool {
	b, ok := t.Underlying().(*types.Basic)
	return ok && b.Info()&types.IsString != 0
}

func helperQuery(pass *analysis.Pass, call *ast.CallExpr) (int, bool) {
	sig, ok := pass.TypesInfo.TypeOf(call.Fun).(*types.Signature)
	if !ok || !sig.Variadic() || sig.Params().Len() < 2 {
		return 0, false
	}
	i := sig.Params().Len() - 2
	elem, _ := sig.Params().At(i + 1).Type().(*types.Slice).Elem().Underlying().(*types.Interface)
	return i, len(call.Args) > i && elem != nil && elem.Empty() && isSQL(sig.Params().At(i).Type())
}

func (s *scope) sqlOf(arg ast.Expr) (string, bool) {
	e := queryExpr(s.pass, arg)
	obj := object(s.pass, ast.Unparen(e))
	sql, ok := s.queries[obj]
	var fact queryFact
	if !ok && obj != nil && s.pass.ImportObjectFact(obj, &fact) {
		sql, ok = fact.SQL, true
	}
	if tv := s.pass.TypesInfo.Types[e]; tv.Value != nil {
		sql, ok = constant.StringVal(tv.Value), true
	}
	return sql, ok
}

func (s *scope) query(arg ast.Expr, sql string, declared engine.Declared) *engine.Query {
	file := s.pass.Fset.Position(arg.Pos()).Filename
	q, _ := projectFor(filepath.Dir(file)).Query(file, sql, declared)
	return q
}

func queryExpr(pass *analysis.Pass, arg ast.Expr) ast.Expr {
	if call, ok := ast.Unparen(arg).(*ast.CallExpr); ok && len(call.Args) == 1 && pass.TypesInfo.Types[call.Fun].IsType() {
		return call.Args[0]
	}
	return arg
}

func queryParams(pass *analysis.Pass, arg ast.Expr) (types.Type, bool) {
	_, p, ok := SQLArgs(pass.TypesInfo.TypeOf(queryExpr(pass, arg)))
	return p, ok
}

func isOption(t types.Type) bool {
	return namedIn("options", t)
}

func fitsArg(pass *analysis.Pass, arg ast.Expr, want types.Type) bool {
	tv := pass.TypesInfo.Types[arg]
	basic, isBasic := want.Underlying().(*types.Basic)
	if !isBasic {
		return types.AssignableTo(tv.Type, want)
	}
	if tv.Value == nil || !untyped(pass, arg) {
		return fitsType(tv.Type, want)
	}
	return basic.Info()&constantFits[tv.Value.Kind()] != 0
}

func fitsType(got, want types.Type) bool {
	basic, isBasic := want.Underlying().(*types.Basic)
	if !isBasic {
		return types.AssignableTo(got, want)
	}
	b, ok := got.Underlying().(*types.Basic)
	return ok && b.Info()&kinds == basic.Info()&kinds
}

const kinds = types.IsBoolean | types.IsInteger | types.IsFloat | types.IsComplex | types.IsString

var constantFits = map[constant.Kind]types.BasicInfo{
	constant.Bool:    types.IsBoolean,
	constant.String:  types.IsString,
	constant.Int:     types.IsNumeric,
	constant.Float:   types.IsFloat | types.IsComplex,
	constant.Complex: types.IsComplex,
}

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
