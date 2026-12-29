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
	return s.settle(s.source(arg))
}

func (s *scope) resolve(e ast.Expr) *query {
	return s.settle(s.follow(e))
}

func (s *scope) settle(q *query, v *types.Var) *query {
	if v != nil {
		return s.holds(v)
	}
	return q
}

func (s *scope) source(arg ast.Expr) (*query, *types.Var) {
	pass := s.pass
	if r, p, ok := SQLArgs(pass.TypesInfo.TypeOf(queryExpr(pass, arg))); ok {
		sql, read := s.sqlOf(arg)
		return &query{sql: sql, read: read, r: r, p: p}, nil
	}
	if tv := pass.TypesInfo.Types[arg]; tv.Value != nil {
		return &query{lit: arg, sql: constant.StringVal(tv.Value), read: true}, nil
	}
	if s.helpers().forwarded[object(pass, ast.Unparen(arg))] {
		return &query{}, nil
	}
	return s.follow(arg)
}

func (s *scope) follow(e ast.Expr) (*query, *types.Var) {
	switch e := ast.Unparen(e).(type) {
	case *ast.Ident:
		if v, ok := s.pass.TypesInfo.Uses[e].(*types.Var); ok && v.Parent() != v.Pkg().Scope() {
			return nil, v
		}
	case *ast.CallExpr:
		return s.returned(e)
	}
	return nil, nil
}

func (s *scope) holds(v *types.Var) *query {
	if q, seen := s.held[v]; seen {
		return q
	}
	s.held[v] = nil
	var held *query
	visited := map[*types.Var]bool{v: true}
	for queue := []*types.Var{v}; len(queue) > 0; queue = queue[1:] {
		for _, w := range s.writes[queue[0]] {
			q, next := s.writtenQuery(w)
			if visited[next] {
				continue
			}
			if known, seen := s.held[next]; seen {
				q = known
			} else if next != nil {
				visited[next] = true
				queue = append(queue, next)
				continue
			}
			if held != nil {
				q = same(held, q)
			}
			if q == nil {
				return nil
			}
			held = q
		}
	}
	s.held[v] = held
	return held
}

func (s *scope) writtenQuery(w write) (*query, *types.Var) {
	if w.value == nil || w.index != 0 {
		return nil, nil
	}
	if _, alias := ast.Unparen(w.value).(*ast.Ident); alias && !isString(s.pass.TypesInfo.TypeOf(w.value)) {
		return nil, nil
	}
	return s.follow(w.value)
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

func (s *scope) returned(call *ast.CallExpr) (*query, *types.Var) {
	if i, driver, ok := s.queryOf(call); ok {
		switch {
		case driver.does("prepares"), driver.does("rebinds"):
			return s.source(call.Args[i])
		case driver.does("expands-lists"):
			expanded := query{}
			if q := s.given(call.Args[i]); q != nil {
				expanded = *q
			}
			expanded.in = true
			return &expanded, nil
		}
		return nil, nil
	}
	if fn, ok := callee(s.pass, call).(*types.Func); ok && callOf(fn).does("returns-statement") {
		return s.follow(call.Args[len(call.Args)-1])
	}
	return nil, nil
}

func (s *scope) queryOf(call *ast.CallExpr) (int, driverCall, bool) {
	fn, ok := callee(s.pass, call).(*types.Func)
	if !ok || fn.Pkg() == nil {
		return 0, driverCall{}, false
	}
	i, ok := plainQuery(s, call, fn)
	return i, callOf(fn), ok
}
