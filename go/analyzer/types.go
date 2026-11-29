package analyzer

import (
	"go/types"
	"strings"
)

// goTypes are the Go types pgx v5 scans a non-null value of sqlType into, preferred first.
func goTypes(sqlType string) []string {
	t := strings.ToUpper(sqlType)
	if i := strings.IndexByte(t, '('); i >= 0 {
		t = t[:i]
	}
	if elem, ok := strings.CutSuffix(t, "[]"); ok {
		var out []string
		for _, e := range goTypes(elem) {
			out = append(out, "[]"+e)
		}
		return out
	}
	switch strings.TrimSpace(t) {
	case "BIGINT", "INT8", "BIGSERIAL":
		return []string{"int64", "int"}
	case "INTEGER", "INT", "INT4", "SERIAL":
		return []string{"int32", "int64", "int"}
	case "SMALLINT", "INT2":
		return []string{"int16", "int32", "int64", "int"}
	case "TEXT", "VARCHAR", "CHARACTER VARYING", "CHAR", "CHARACTER", "CITEXT", "NAME":
		return []string{"string"}
	case "BOOLEAN", "BOOL":
		return []string{"bool"}
	case "DOUBLE PRECISION", "FLOAT8", "FLOAT":
		return []string{"float64"}
	case "REAL", "FLOAT4":
		return []string{"float32", "float64"}
	case "NUMERIC", "DECIMAL":
		return []string{"pgtype.Numeric", "float64", "string"}
	case "TIMESTAMPTZ", "TIMESTAMP WITH TIME ZONE", "TIMESTAMP", "TIMESTAMP WITHOUT TIME ZONE", "DATE":
		return []string{"time.Time"}
	case "UUID":
		return []string{"pgtype.UUID", "uuid.UUID", "[16]byte", "string"}
	case "BYTEA":
		return []string{"[]byte"}
	}
	return nil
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
	got := []string{typeName(t), typeName(t.Underlying())}
	for _, w := range want {
		for _, g := range got {
			if g == w || strings.HasSuffix(w, "UUID") && strings.HasSuffix(g, "UUID") {
				return true, want
			}
		}
	}
	return false, want
}
