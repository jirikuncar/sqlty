package analyzer

import (
	"go/ast"
	"go/constant"
	"go/token"
	"go/types"
)

type query struct {
	lit  ast.Expr
	sql  string
	read bool
	r, p types.Type
	in   bool
}

type write struct {
	value ast.Expr
	index int
}

func (s *scope) collectWrites() {
	for _, file := range s.pass.Files {
		ast.Inspect(file, func(node ast.Node) bool {
			switch n := node.(type) {
			case *ast.AssignStmt:
				if n.Tok != token.ASSIGN && n.Tok != token.DEFINE {
					s.written(n.Lhs[0], write{})
					return true
				}
				s.assigned(n.Lhs, n.Rhs)
			case *ast.ValueSpec:
				names := make([]ast.Expr, len(n.Names))
				for i, id := range n.Names {
					names[i] = id
					if i < len(n.Values) {
						s.constant(id, n.Values[i])
					}
				}
				s.assigned(names, n.Values)
			case *ast.RangeStmt:
				s.written(n.Key, write{})
				s.written(n.Value, write{})
			case *ast.UnaryExpr:
				if n.Op == token.AND {
					s.written(n.X, write{})
				}
			case *ast.FuncDecl:
				s.parameters(n.Recv)
			case *ast.FuncType:
				s.parameters(n.Params)
			}
			return true
		})
	}
}

func (s *scope) constant(id *ast.Ident, value ast.Expr) {
	tv := s.pass.TypesInfo.Types[value]
	if tv.Value == nil || !isSQL(tv.Type) {
		return
	}
	obj := s.pass.TypesInfo.Defs[id]
	s.queries[obj] = constant.StringVal(tv.Value)
	if obj.Exported() && obj.Parent() == s.pass.Pkg.Scope() && len(s.pass.Analyzer.FactTypes) > 0 {
		s.pass.ExportObjectFact(obj, &queryFact{constant.StringVal(tv.Value)})
	}
}

func (s *scope) parameters(list *ast.FieldList) {
	if list == nil {
		return
	}
	for _, field := range list.List {
		for _, id := range field.Names {
			s.written(id, write{})
		}
	}
}

func (s *scope) assigned(lhs, rhs []ast.Expr) {
	for i, e := range lhs {
		switch len(rhs) {
		case 0:
		case len(lhs):
			s.written(e, write{rhs[i], 0})
		default:
			s.written(e, write{rhs[0], i})
		}
	}
}

func (s *scope) written(e ast.Expr, w write) {
	if id, ok := ast.Unparen(e).(*ast.Ident); ok {
		if v, ok := s.pass.TypesInfo.ObjectOf(id).(*types.Var); ok {
			s.writes[v] = append(s.writes[v], w)
		}
	}
}

func (s *scope) given(arg ast.Expr) *query {
	pass := s.pass
	if r, p, ok := SQLArgs(pass.TypesInfo.TypeOf(queryExpr(pass, arg))); ok {
		sql, read := s.sqlOf(arg)
		return &query{sql: sql, read: read, r: r, p: p}
	}
	if tv := pass.TypesInfo.Types[arg]; tv.Value != nil {
		return &query{lit: arg, sql: constant.StringVal(tv.Value), read: true}
	}
	if s.helpers().forwarded[object(pass, ast.Unparen(arg))] {
		return &query{}
	}
	return s.resolve(arg)
}

func (s *scope) resolve(e ast.Expr) *query {
	switch e := ast.Unparen(e).(type) {
	case *ast.Ident:
		if v, ok := s.pass.TypesInfo.Uses[e].(*types.Var); ok && v.Parent() != v.Pkg().Scope() {
			return s.holds(v)
		}
	case *ast.CallExpr:
		return s.returned(e)
	}
	return nil
}

func (s *scope) holds(v *types.Var) *query {
	if q, seen := s.held[v]; seen {
		return q
	}
	s.held[v] = nil
	var held *query
	for _, w := range s.writes[v] {
		if s.rebindsItself(w, v) {
			continue
		}
		q := s.writtenQuery(w)
		if held != nil {
			q = same(held, q)
		}
		if q == nil {
			return nil
		}
		held = q
	}
	s.held[v] = held
	return held
}

func (s *scope) writtenQuery(w write) *query {
	if w.value == nil || w.index != 0 {
		return nil
	}
	if _, alias := ast.Unparen(w.value).(*ast.Ident); alias && !isString(s.pass.TypesInfo.TypeOf(w.value)) {
		return nil
	}
	return s.resolve(w.value)
}

func (s *scope) rebindsItself(w write, v *types.Var) bool {
	call, ok := w.value.(*ast.CallExpr)
	if !ok {
		return false
	}
	i, driver, ok := s.queryOf(call)
	return ok && driver.does("rebinds") && object(s.pass, ast.Unparen(call.Args[i])) == v
}

func same(a, b *query) *query {
	if b == nil || a.in != b.in {
		return nil
	}
	binds := a.p == nil && b.p == nil || a.p != nil && b.p != nil && types.Identical(a.p, b.p)
	switch {
	case binds && a.read == b.read && a.sql == b.sql:
		return a
	case a.in:
		return &query{in: true}
	case binds && a.p != nil:
		return &query{r: a.r, p: a.p}
	}
	return nil
}

func (s *scope) returned(call *ast.CallExpr) *query {
	if i, driver, ok := s.queryOf(call); ok {
		q := s.given(call.Args[i])
		switch {
		case driver.does("prepares"), driver.does("rebinds"):
			return q
		case driver.does("expands-lists") && q == nil:
			return &query{in: true}
		case driver.does("expands-lists"):
			expanded := *q
			expanded.in = true
			return &expanded
		}
		return nil
	}
	if fn, ok := callee(s.pass, call).(*types.Func); ok && callOf(fn).does("returns-statement") {
		return s.resolve(call.Args[len(call.Args)-1])
	}
	return nil
}

func (s *scope) queryOf(call *ast.CallExpr) (int, driverCall, bool) {
	fn, ok := callee(s.pass, call).(*types.Func)
	if !ok || fn.Pkg() == nil {
		return 0, driverCall{}, false
	}
	i, ok := plainQuery(s, call, fn)
	return i, callOf(fn), ok
}
