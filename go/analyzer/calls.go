package analyzer

import (
	"go/ast"
	"go/types"
	"slices"
	"strings"

	"golang.org/x/tools/go/analysis"

	"github.com/jirikuncar/sqlty/go/engine"
)

type use struct {
	call     *ast.CallExpr
	driver   driverCall
	query    *query
	dest     ast.Expr
	args     []ast.Expr
	spread   bool
	variadic bool
	prepared bool
}

func checkCall(s *scope, call *ast.CallExpr) {
	if i, driver, ok := s.queryOf(call); ok {
		if driver.does("rebinds") {
			return
		}
		if _, typed := queryParams(s.pass, call.Args[i]); !typed || driver.call != nil {
			s.checkQueryCall(call, driver, i)
			return
		}
	}
	if fn, ok := callee(s.pass, call).(*types.Func); ok && callOf(fn).does("runs-prepared") {
		s.checkStatement(call, fn)
		return
	}
	if call.Ellipsis.IsValid() {
		return
	}
	if i, ok := helperQuery(s.pass, call); ok {
		s.check(use{call: call, query: s.given(call.Args[i]), args: call.Args[i+1:], variadic: true})
	}
}

func (s *scope) checkQueryCall(call *ast.CallExpr, driver driverCall, i int) {
	q := s.given(call.Args[i])
	if q == nil {
		report(s.pass, call.Args[i].Pos(), "dynamic-query", "query is not a constant string, so it is not checked")
		return
	}
	if q.in && !driver.scans() || q.p != nil && !driver.judges() {
		return
	}
	sig := s.pass.TypesInfo.TypeOf(call.Fun).(*types.Signature)
	u := useOf(call, driver, q, i-1, i+1)
	u.variadic = sig.Variadic() && i == sig.Params().Len()-2
	s.check(u)
}

func (s *scope) checkStatement(call *ast.CallExpr, fn *types.Func) {
	q := s.resolve(ast.Unparen(call.Fun).(*ast.SelectorExpr).X)
	if q == nil || len(call.Args) == 1 && isTuple(s.pass.TypesInfo.TypeOf(call.Args[0])) {
		return
	}
	i := fn.Signature().Params().Len() - 1
	u := useOf(call, callOf(fn), q, i-1, i)
	u.variadic, u.prepared = true, true
	s.check(u)
}

func useOf(call *ast.CallExpr, driver driverCall, q *query, dest, args int) use {
	u := use{call: call, driver: driver, query: q, args: call.Args[args:], spread: call.Ellipsis.IsValid() || q.in}
	if driver.scans() {
		u.dest = call.Args[dest]
	}
	return u
}

func isTuple(t types.Type) bool {
	_, ok := t.(*types.Tuple)
	return ok
}

func (s *scope) check(u use) {
	q := u.query
	at := strings.Contains(q.sql, "@")
	if q.p == nil && !q.read || q.p != nil && at && u.spread {
		return
	}
	call := &engine.Call{Named: u.driver.does("named-params"), Prepared: u.prepared, Lists: u.driver.does("expands-lists") || q.in}
	call.Styled = u.dest != nil || u.driver.does("prepares")
	if u.driver.driver != nil {
		call.Driver = u.driver.driver.Name
	}
	declared := engine.Declared{Call: call}
	var kinds []types.Type
	if q.p != nil {
		declared.Signature, kinds = describeSignature(q.p)
	}
	if !u.spread {
		s.describeArgs(u, call, kinds)
	}
	if u.dest != nil && q.read {
		declared.Row = s.describeDest(u)
	}
	if lit := q.lit; q.p == nil {
		first := !s.reported[lit.Pos()]
		s.reported[lit.Pos()] = true
		if judged := askAt(s.pass, lit, q.sql, declared, first); judged != nil {
			reportJudged(s.pass, u.call.Pos(), judged.Judged)
		}
		return
	}
	binds := call.Named || call.Bound != nil
	if binds && !q.read || !binds && !at && call.Given == nil && !call.Styled {
		return
	}
	if judged := s.query(u.call, q.sql, declared); judged != nil {
		reportJudged(s.pass, u.call.Pos(), judged.Judged)
	}
}

func (s *scope) describeArgs(u use, call *engine.Call, kinds []types.Type) {
	pass, typed := s.pass, u.query.p != nil
	if call.Named {
		if typed && len(u.args) == 1 {
			s.bindNamed(u, call, kinds)
		}
		return
	}
	options := slices.ContainsFunc(u.args, func(a ast.Expr) bool { return isOption(pass.TypesInfo.TypeOf(a)) })
	if !typed && u.variadic && !options {
		call.Args = new(len(u.args))
	}
	if u.driver.does("expands-lists") {
		call.Given = expanded(pass, u.args)
		return
	}
	bound, named := boundArgs(pass, u.args)
	call.Bound = bound
	switch {
	case !typed:
	case bound != nil:
		call.Given = givenArgs(named, kinds)
	case u.variadic && !options:
		call.Given = []engine.Given{}
		for _, a := range u.args {
			g := fitted(pass.TypesInfo.TypeOf(a), kinds, func(want types.Type) bool { return fitsArg(pass, a, want) })
			g.At = new(int(a.Pos()))
			call.Given = append(call.Given, g)
		}
	}
}

func fitted(t types.Type, kinds []types.Type, fits func(want types.Type) bool) engine.Given {
	g := engine.Given{Type: typeName(t)}
	for i, want := range kinds {
		if fits(want) {
			g.Fits = append(g.Fits, i)
		}
	}
	return g
}

func givenArgs(named []namedArg, kinds []types.Type) []engine.Given {
	var given []engine.Given
	for _, n := range named {
		g := fitted(n.typ, kinds, n.fits)
		g.Path = []engine.Part{{Name: n.name, Tag: true}}
		given = append(given, g)
	}
	return given
}

func expanded(pass *analysis.Pass, args []ast.Expr) []engine.Given {
	var given []engine.Given
	for _, a := range args {
		t := pass.TypesInfo.TypeOf(a)
		g := engine.Given{Path: []engine.Part{{Name: types.ExprString(a)}}, Type: typeName(t), At: new(int(a.Pos()))}
		if ptr, ok := t.Underlying().(*types.Pointer); ok && expands(ptr.Elem()) && !encodes(t) {
			g.Expands = "pointer"
		} else if expands(t) && !encodes(t) {
			g.Expands = "list"
		}
		given = append(given, g)
	}
	return given
}

func expands(t types.Type) bool {
	_, ok := t.Underlying().(*types.Slice)
	return ok && !types.Identical(t, types.NewSlice(types.Typ[types.Byte]))
}

func (s *scope) bindNamed(u use, call *engine.Call, kinds []types.Type) {
	pass, arg := s.pass, u.args[0]
	call.At = new(int(arg.Pos()))
	t := pass.TypesInfo.TypeOf(arg)
	if _, ok := t.Underlying().(*types.Map); ok {
		if named := mapArgs(pass, arg); named != nil {
			call.Bound, call.Given = &engine.Bound{By: "map"}, givenArgs(named, kinds)
		}
		return
	}
	if slice, ok := t.Underlying().(*types.Slice); ok && !u.prepared {
		t = slice.Elem()
	}
	for {
		ptr, ok := t.Underlying().(*types.Pointer)
		if !ok {
			break
		}
		t = ptr.Elem()
	}
	switch st := t.Underlying().(type) {
	case *types.Slice:
		call.Bound = &engine.Bound{By: "unfit", Of: typeName(pass.TypesInfo.TypeOf(arg))}
		call.Given = []engine.Given{}
	case *types.Struct:
		by := s.naming(u)
		if by == nil {
			return
		}
		found, ok := by.fields(st)
		if !ok {
			return
		}
		call.Bound = &engine.Bound{By: "struct", Of: typeName(t), Tag: by.tag, Mapper: by.mapper}
		call.Given = []engine.Given{}
		for _, f := range found {
			g := fitted(f.v.Type(), kinds, func(want types.Type) bool { return fitsType(f.v.Type(), want) })
			g.Path, g.Mapper, g.Also = f.path, f.mapper, f.also
			call.Given = append(call.Given, g)
		}
	}
}
