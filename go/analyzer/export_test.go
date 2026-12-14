package analyzer

import "go/types"

func DriverCall(fn *types.Func) string {
	if c := callOf(fn); c.call != nil {
		return c.call.ID
	}
	return ""
}

func StructArgNames(t types.Type) []string {
	return argNames(structArgs(t))
}
