package analyzer

import (
	"fmt"
	"go/types"
	"slices"
	"strings"

	"github.com/jirikuncar/sqlty/go/engine"
)

var databaseSQLTypes = map[string]map[string][]string{
	"mysql": {
		"TINYINT(1)":  {"bool", "int8", "int16", "int32", "int64", "int"},
		"BOOLEAN":     {"bool", "int8", "int16", "int32", "int64", "int"},
		"TINYINT":     {"int8", "int16", "int32", "int64", "int"},
		"SMALLINT":    {"int16", "int32", "int64", "int"},
		"MEDIUMINT":   {"int32", "int64", "int"},
		"INT":         {"int32", "int64", "int"},
		"BIGINT":      {"int64", "int"},
		"YEAR":        {"int16", "int32", "int64", "int"},
		"UTINYINT":    {"byte", "uint16", "uint32", "uint64", "uint", "int16", "int32", "int64", "int"},
		"USMALLINT":   {"uint16", "uint32", "uint64", "uint", "int32", "int64", "int"},
		"UMEDIUMINT":  {"uint32", "uint64", "uint", "int32", "int64", "int"},
		"UINT":        {"uint32", "uint64", "uint", "int64", "int"},
		"UBIGINT":     {"uint64", "uint"},
		"BIT":         {"[]byte"},
		"FLOAT":       {"float32", "float64"},
		"DOUBLE":      {"float64"},
		"DECIMAL":     {"string", "[]byte", "float64"},
		"CHAR":        {"string", "[]byte"},
		"VARCHAR":     {"string", "[]byte"},
		"TEXT":        {"string", "[]byte"},
		"ENUM":        {"string", "[]byte"},
		"SET":         {"string", "[]byte"},
		"JSON":        {"[]byte", "string"},
		"BINARY":      {"[]byte", "string"},
		"VARBINARY":   {"[]byte", "string"},
		"BLOB":        {"[]byte", "string"},
		"DATE":        {"time.Time", "string", "[]byte"},
		"DATETIME":    {"time.Time", "string", "[]byte"},
		"TIMESTAMPTZ": {"time.Time", "string", "[]byte"},
		"TIME":        {"string", "[]byte"},
	},
	"sqlite": {
		"INT":              {"int64", "int"},
		"TINYINT":          {"int64", "int"},
		"SMALLINT":         {"int64", "int"},
		"MEDIUMINT":        {"int64", "int"},
		"BIGINT":           {"int64", "int"},
		"UNSIGNED_BIG_INT": {"int64", "int"},
		"BOOLEAN":          {"bool"},
		"FLOAT":            {"float64"},
		"DOUBLE":           {"float64"},
		"DOUBLE_PRECISION": {"float64"},
		"DECIMAL":          {"float64", "string"},
		"CHAR":             {"string", "[]byte"},
		"VARCHAR":          {"string", "[]byte"},
		"TEXT":             {"string", "[]byte"},
		"JSON":             {"string", "[]byte"},
		"UUID":             {"string", "[]byte"},
		"VARBINARY":        {"[]byte", "string"},
		"DATE":             {"time.Time", "string"},
		"DATETIME":         {"time.Time", "string"},
		"TIMESTAMP":        {"time.Time", "string"},
		"TIME":             {"string"},
	},
}

var bindsToo = map[string]map[string][]string{
	"sqlite": {"BOOLEAN": {"int64", "int"}},
}

func goTypes(dialect, sqlType string) []string {
	if elem, ok := strings.CutPrefix(sqlType, "ARRAY<"); ok {
		var out []string
		for _, e := range goTypes(dialect, strings.TrimSuffix(elem, ">")) {
			out = append(out, "[]"+e)
		}
		return out
	}
	name, _, _ := strings.Cut(sqlType, "(")
	if byName, ok := databaseSQLTypes[dialect]; ok {
		if want, ok := byName[sqlType]; ok {
			return want
		}
		return byName[name]
	}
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

func scansWhole(t types.Type) bool {
	if n, ok := types.Unalias(t).(*types.Named); ok && n.Obj().Pkg() != nil && n.Obj().Pkg().Path() == "time" && n.Obj().Name() == "Time" {
		return true
	}
	return scanner(t)
}

func scans(t types.Type) bool {
	return hasMethod(types.NewPointer(t), "Scan", 1, 1)
}

func scanner(t types.Type) bool {
	if !scans(t) {
		return false
	}
	obj, _, _ := types.LookupFieldOrMethod(types.NewPointer(t), false, nil, "Scan")
	m := obj.(*types.Func)
	in, ok := m.Signature().Params().At(0).Type().Underlying().(*types.Interface)
	return ok && in.Empty() && types.Identical(m.Signature().Results().At(0).Type(), types.Universe.Lookup("error").Type())
}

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

func columnTypes(dialect string, c engine.Column) []string {
	if c.SQLType == nil {
		return nil
	}
	if want := goTypes(dialect, *c.SQLType); want != nil {
		return want
	}
	if c.PythonType != nil && (strings.HasPrefix(*c.PythonType, "typing.Literal['") || strings.HasPrefix(*c.PythonType, `typing.Literal["`)) {
		return []string{"string", "[]byte"}
	}
	return nil
}

func paramTypes(dialect string, sqlType *string) []string {
	want := columnTypes(dialect, engine.Column{SQLType: sqlType})
	if want == nil {
		return nil
	}
	return slices.Concat(want, bindsToo[dialect][*sqlType])
}

// GoType is the Go type a field scanning column c of a query in dialect is best declared
// as, such as *string for a nullable TEXT; "" when sqlty does not know one.
func GoType(dialect string, c engine.Column) string {
	want := columnTypes(dialect, c)
	if want == nil {
		return ""
	}
	if c.Nullable != nil && *c.Nullable && !strings.HasPrefix(want[0], "pgtype.") {
		return "*" + want[0]
	}
	return want[0]
}

func fitsOverride(t types.Type, spelled string) bool {
	t = types.Unalias(t)
	full := types.TypeString(t, func(p *types.Package) string { return p.Path() })
	return full == spelled || canonical(t) == spelled || canonical(t.Underlying()) == spelled || types.IsInterface(t)
}

var dialectNames = map[string]string{"postgres": "PostgreSQL", "mysql": "MySQL", "sqlite": "SQLite"}

func dialectName(dialect string) string {
	if name, ok := dialectNames[dialect]; ok {
		return name
	}
	return dialect
}

func shortName(spelled string) string {
	if slash := strings.LastIndexByte(spelled, '/'); slash >= 0 {
		return spelled[slash+1:]
	}
	return spelled
}
