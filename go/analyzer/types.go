package analyzer

import (
	"fmt"
	"go/types"
	"strings"
)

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
