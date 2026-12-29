package analyzer

import (
	"go/ast"
	"go/constant"
	"go/token"
	"go/types"
	"reflect"
	"slices"
	"strings"
	"unicode"

	"github.com/jirikuncar/sqlty/go/engine"
)

const unknownMapper = "unknown"

type settings struct {
	tag    *string
	mapper string
	unread bool
	oneDB  bool
}

type naming struct {
	library string
	tag     string
	mapper  string
	scany   bool
	also    *naming
}

type mapped struct {
	v      *types.Var
	path   []engine.Part
	mapper string
	also   bool
}

func (s *scope) naming(u use) *naming {
	names := &naming{library: u.driver.driver.Name, tag: "db", mapper: u.driver.call.DestNames, scany: u.driver.call.DestNames == "snake"}
	set := &settings{}
	if u.driver.does("configured-names") {
		s.configure(u.driver.driver, ast.Unparen(u.call.Fun).(*ast.SelectorExpr).X, set, map[*types.Var]bool{})
	} else {
		set = s.packageNames(u.driver.driver)
	}
	if set.unread {
		return nil
	}
	if set.oneDB {
		names.also = new(*names)
	}
	if set.tag != nil {
		names.tag = *set.tag
	}
	if set.mapper != "" {
		names.mapper = set.mapper
	}
	return names
}

func (s *scope) packageNames(d *engine.Driver) *settings {
	if set, ok := s.names[d]; ok {
		return set
	}
	set := &settings{}
	s.names[d] = set
	unread := map[*ast.Ident]bool{}
	for id, obj := range s.pass.TypesInfo.Uses {
		if qualifies(d.Mappers, qualified(obj)) {
			unread[id] = true
		}
	}
	if len(unread) == 0 {
		return set
	}
	var found []*settings
	read := func(target ast.Expr, args []ast.Expr) {
		id := named(target)
		if roles, ok := d.Configures[qualified(s.pass.TypesInfo.Uses[id])]; ok && unread[id] {
			delete(unread, id)
			v, isVar := s.pass.TypesInfo.Uses[id].(*types.Var)
			one := &settings{oneDB: !isVar || v.IsField()}
			s.apply(d, roles, args, one, map[*types.Var]bool{})
			found = append(found, one)
		}
	}
	for _, file := range s.pass.Files {
		ast.Inspect(file, func(node ast.Node) bool {
			switch n := node.(type) {
			case *ast.CallExpr:
				read(n.Fun, n.Args)
			case *ast.AssignStmt:
				for i, e := range n.Lhs {
					if len(n.Rhs) == len(n.Lhs) && n.Tok == token.ASSIGN {
						read(e, n.Rhs[i:i+1])
					}
				}
			}
			return true
		})
	}
	set.unread = len(unread) > 0
	for i, one := range found {
		set.merge(one, i == 0)
	}
	return set
}

func (set *settings) merge(one *settings, first bool) {
	set.unread = set.unread || one.unread || !first && one.key() != set.key()
	set.oneDB = set.oneDB || one.oneDB
	set.tag = one.tag
	if !first && one.mapper != set.mapper {
		one.mapper = unknownMapper
	}
	set.mapper = one.mapper
}

func (set *settings) key() string {
	if set.tag == nil {
		return "db"
	}
	return *set.tag
}

func named(e ast.Expr) *ast.Ident {
	switch e := ast.Unparen(e).(type) {
	case *ast.Ident:
		return e
	case *ast.SelectorExpr:
		return e.Sel
	}
	return nil
}

func (s *scope) configure(d *engine.Driver, e ast.Expr, set *settings, seen map[*types.Var]bool) {
	switch e := ast.Unparen(e).(type) {
	case *ast.Ident:
		v, _ := s.pass.TypesInfo.Uses[e].(*types.Var)
		if writes := s.writes[v]; len(writes) == 1 && writes[0].value != nil && writes[0].index == 0 && !seen[v] {
			seen[v] = true
			s.configure(d, writes[0].value, set, seen)
			return
		}
	case *ast.CallExpr:
		if roles, ok := d.Configures[qualified(callee(s.pass, e))]; ok && !e.Ellipsis.IsValid() {
			s.apply(d, roles, e.Args, set, seen)
			return
		}
	}
	set.unread = true
}

func (s *scope) apply(d *engine.Driver, roles []string, args []ast.Expr, set *settings, seen map[*types.Var]bool) {
	if slices.Contains(roles, "exact") {
		set.mapper = "exact"
	}
	for i, arg := range args {
		switch roles[min(i, len(roles)-1)] {
		case "tag":
			if key := s.pass.TypesInfo.Types[arg].Value; key != nil {
				set.tag = new(constant.StringVal(key))
			} else {
				set.unread = true
			}
		case "names":
			set.mapper = unknownMapper
			if mapper, ok := d.MapperFunctions[qualified(object(s.pass, ast.Unparen(arg)))]; ok {
				set.mapper = mapper
			}
		default:
			s.configure(d, arg, set, seen)
		}
	}
}

func (by *naming) whole(t types.Type) bool {
	if by.scany {
		return scanner(t)
	}
	st := t.Underlying().(*types.Struct)
	return scanner(t) || !slices.ContainsFunc(slices.Collect(st.Fields()), func(f *types.Var) bool { return f.Exported() || f.Embedded() })
}

func depth(sql string) int {
	words := strings.FieldsFunc(sql, func(r rune) bool { return r != '.' && r != '_' && !unicode.IsLetter(r) && !unicode.IsDigit(r) })
	most := 0
	for _, word := range words {
		most = max(most, strings.Count(word, "."))
	}
	return most + 1
}

func steps(path []engine.Part) int {
	named := 0
	for _, part := range path {
		if part.Name != "" {
			named++
		}
	}
	return named
}

func (by *naming) fields(st *types.Struct, depth int) ([]mapped, bool) {
	type queued struct {
		st   *types.Struct
		path []engine.Part
		seen []types.Type
	}
	var out []mapped
	tagged := true
	for queue := []queued{{st, nil, nil}}; len(queue) > 0; queue = queue[1:] {
		at := queue[0]
		for i := range at.st.NumFields() {
			f := at.st.Field(i)
			part := engine.Part{Name: f.Name()}
			if tag, ok := reflect.StructTag(at.st.Tag(i)).Lookup(by.tag); ok {
				part.Name, _, _ = strings.Cut(tag, ",")
				part.Tag = true
			}
			if part.Tag && part.Name == "-" || !f.Exported() && !f.Embedded() {
				continue
			}
			path := at.path
			if part.Tag || !f.Embedded() {
				path = append(slices.Clone(at.path), part)
			}
			if !f.Embedded() {
				out = append(out, mapped{v: f, path: path, mapper: by.mapper})
				tagged = tagged && part.Tag
			}
			if steps(path) == depth {
				continue
			}
			inner := f.Type()
			if ptr, ok := inner.Underlying().(*types.Pointer); ok {
				inner = ptr.Elem()
			}
			if by.mapper == unknownMapper && scansWhole(inner) {
				continue
			}
			if nested, ok := inner.Underlying().(*types.Struct); ok && !slices.ContainsFunc(at.seen, func(t types.Type) bool { return types.Identical(t, f.Type()) }) {
				queue = append(queue, queued{nested, path, append(slices.Clone(at.seen), f.Type())})
			}
		}
	}
	if by.also != nil {
		others, _ := by.also.fields(st, depth)
		for _, other := range others {
			other.also = true
			out = append(out, other)
		}
	}
	return out, tagged || by.mapper != unknownMapper
}

func (s *scope) describeDest(u use) *engine.Row {
	r, dest := u.query.r, s.pass.TypesInfo.TypeOf(u.dest)
	ptr, ok := dest.Underlying().(*types.Pointer)
	by := s.naming(u)
	if !ok || by == nil || r != nil && isNoRows(r) {
		return nil
	}
	row := ptr.Elem()
	if _, generic := row.(*types.TypeParam); generic {
		return nil
	}
	library := &engine.Library{Name: by.library, Mapper: by.mapper, At: int(u.dest.Pos()), Depth: depth(u.query.sql)}
	if u.driver.call.Dest == "slice" {
		slice, ok := row.Underlying().(*types.Slice)
		if !ok {
			library.Slice = new(bool)
			return &engine.Row{Name: typeName(row), Library: library}
		}
		row = slice.Elem()
		if elem, ok := row.(*types.Pointer); ok && (!by.scany || isStruct(elem.Elem()) && !scanner(elem.Elem())) {
			row = elem.Elem()
		}
	}
	if m, ok := row.Underlying().(*types.Map); by.scany && ok && types.Identical(m.Key().Underlying(), types.Typ[types.String]) {
		return nil
	}
	if types.IsInterface(row) {
		return nil
	}
	library.Judged = r == nil || !types.Identical(row, r)
	reached := &described{}
	out := &engine.Row{Name: typeName(row), Library: library}
	st, ok := row.Underlying().(*types.Struct)
	if !ok || by.whole(row) {
		value := reached.describe(row)
		out.Value, out.Structs = &value, reached.structs
		if !ok || !by.scany {
			return out
		}
	}
	found, ok := by.fields(st, library.Depth)
	if !ok {
		return nil
	}
	for _, f := range found {
		field := reached.describe(f.v.Type())
		field.Name, field.Path, field.Mapper, field.Also = f.v.Name(), f.path, f.mapper, f.also
		out.Fields = append(out.Fields, field)
	}
	out.Structs = reached.structs
	return out
}
