package analyzer

import (
	"fmt"
	"go/types"
	"strings"

	"github.com/jirikuncar/sqlty/go/engine"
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
	case "INTERVAL":
		return []string{"pgtype.Interval", "time.Duration"}
	case "INET", "CIDR":
		return []string{"netip.Prefix", "netip.Addr", "net.IPNet", "net.IP"}
	case "MACADDR":
		return []string{"net.HardwareAddr"}
	case "OID":
		return []string{"uint32"}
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

// accepts tells whether a Go value of type t takes a non-null value pgx gives as one of
// want, or converts with custom (as every pgtype type does); interfaces take any.
func accepts(t types.Type, want []string, custom func(types.Type) bool) bool {
	got := []string{canonical(t), canonical(t.Underlying())}
	for _, w := range want {
		for _, g := range got {
			if g == w {
				return true
			}
		}
	}
	return types.IsInterface(t) || custom(t)
}

// scans tells whether *t is a sql.Scanner, which pgx scans a value into.
func scans(t types.Type) bool {
	return hasMethod(types.NewPointer(t), "Scan", 1, 1)
}

// encodes tells whether t is a driver.Valuer, which pgx encodes a parameter with.
func encodes(t types.Type) bool {
	return hasMethod(t, "Value", 0, 2)
}

func hasMethod(t types.Type, name string, params, results int) bool {
	obj, _, _ := types.LookupFieldOrMethod(t, false, nil, name)
	m, ok := obj.(*types.Func)
	if !ok {
		return false
	}
	sig := m.Signature()
	return sig.Params().Len() == params && sig.Results().Len() == results
}

// columnTypes are the Go types column c scans into: those of its SQL type, else strings
// for an enum, whose labels the engine answers as a Literal; nil when unknown.
func columnTypes(c engine.Column) []string {
	if c.SQLType == nil {
		return nil
	}
	if want := goTypes(*c.SQLType); want != nil {
		return want
	}
	if c.PythonType != nil && (strings.HasPrefix(*c.PythonType, "typing.Literal['") || strings.HasPrefix(*c.PythonType, `typing.Literal["`)) {
		return []string{"string", "[]byte"}
	}
	return nil
}

// GoType is the Go type a field scanning column c is best declared as, such as *string for
// a nullable TEXT; "" when sqlty does not know one.
func GoType(c engine.Column) string {
	want := columnTypes(c)
	if want == nil {
		return ""
	}
	if c.Nullable != nil && *c.Nullable && !strings.HasPrefix(want[0], "pgtype.") {
		return "*" + want[0]
	}
	return want[0]
}
