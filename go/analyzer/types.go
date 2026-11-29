package analyzer

import (
	"fmt"
	"go/types"
	"strings"
)

// goTypes are the Go types pgx v5 scans a non-null value of sqlType into, preferred first.
// sqlType is the engine's canonical name: INT for INTEGER, VARBINARY for BYTEA, ARRAY<T>.
func goTypes(sqlType string) []string {
	if elem, ok := strings.CutPrefix(sqlType, "ARRAY<"); ok {
		var out []string
		for _, e := range goTypes(strings.TrimSuffix(elem, ">")) {
			out = append(out, "[]"+e)
		}
		return out
	}
	name, _, _ := strings.Cut(sqlType, "(")
	switch name {
	case "BIGINT", "BIGSERIAL":
		return []string{"int64", "int"}
	case "INT", "SERIAL":
		return []string{"int32", "int64", "int"}
	case "SMALLINT", "SMALLSERIAL":
		return []string{"int16", "int32", "int64", "int"}
	case "TEXT", "VARCHAR", "CHAR", "CITEXT", "NAME":
		return []string{"string", "[]byte"}
	case "BOOLEAN":
		return []string{"bool"}
	case "DOUBLE":
		return []string{"float64"}
	case "FLOAT":
		return []string{"float32", "float64"}
	case "DECIMAL":
		return []string{"pgtype.Numeric", "float64", "string"}
	case "TIMESTAMPTZ", "TIMESTAMP", "DATE":
		return []string{"time.Time"}
	case "UUID":
		return []string{"pgtype.UUID", "uuid.UUID", "[16]byte", "string"}
	case "VARBINARY":
		return []string{"[]byte"}
	}
	return nil
}

// canonical spells t as goTypes does: byte for uint8, at any depth of slices and arrays.
func canonical(t types.Type) string {
	switch t := t.(type) {
	case *types.Basic:
		if t.Kind() == types.Uint8 {
			return "byte"
		}
	case *types.Slice:
		return "[]" + canonical(t.Elem())
	case *types.Array:
		return fmt.Sprintf("[%d]%s", t.Len(), canonical(t.Elem()))
	}
	return typeName(t)
}

func typeName(t types.Type) string {
	return types.TypeString(t, func(p *types.Package) string { return p.Name() })
}

// nullable unwraps the types that hold NULL: *T, sql.NullX (to its value field) and pgtype.X.
func nullable(t types.Type) (types.Type, bool) {
	if p, ok := t.(*types.Pointer); ok {
		return p.Elem(), true
	}
	n, ok := types.Unalias(t).(*types.Named)
	if !ok || n.Obj().Pkg() == nil {
		return t, false
	}
	switch n.Obj().Pkg().Path() {
	case "github.com/jackc/pgx/v5/pgtype":
		return t, true
	case "database/sql":
		if st, ok := n.Underlying().(*types.Struct); ok && strings.HasPrefix(n.Obj().Name(), "Null") && st.NumFields() > 0 {
			return st.Field(0).Type(), true
		}
	}
	return t, false
}

// accepts tells whether a Go value of type t takes a non-null sqlType; unknown types,
// interfaces and pgtype types do.
func accepts(t types.Type, sqlType string) (bool, []string) {
	want := goTypes(sqlType)
	if want == nil || types.IsInterface(t) {
		return true, want
	}
	if n, ok := types.Unalias(t).(*types.Named); ok && n.Obj().Pkg() != nil && n.Obj().Pkg().Name() == "pgtype" {
		return true, want
	}
	got := []string{canonical(t), canonical(t.Underlying())}
	for _, w := range want {
		for _, g := range got {
			if g == w || strings.HasSuffix(w, "UUID") && strings.HasSuffix(g, "UUID") {
				return true, want
			}
		}
	}
	return false, want
}
