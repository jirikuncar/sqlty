package analyzer

import (
	"go/types"
	"slices"
	"strings"
	"sync"

	"github.com/jirikuncar/sqlty/go/engine"
)

type driverCall struct {
	driver *engine.Driver
	call   *engine.DriverCall
}

func (d driverCall) does(behaviour string) bool {
	return d.call != nil && slices.Contains(d.call.Behaviours, behaviour)
}

func (d driverCall) scans() bool {
	return d.call != nil && d.call.Dest != ""
}

func (d driverCall) judges() bool {
	return d.call != nil && !d.does("expands-lists") && (!d.does("prepares") || d.does("named-params"))
}

type driverIndex struct {
	methods   map[string][]driverCall
	functions map[string]driverCall
	patterns  map[string][]string
}

var index = sync.OnceValue(func() *driverIndex {
	tables := engine.LoadDrivers()
	index := &driverIndex{methods: map[string][]driverCall{}, functions: map[string]driverCall{}, patterns: map[string][]string{}}
	for i := range tables.Drivers {
		d := &tables.Drivers[i]
		for j := range d.Calls {
			c := driverCall{d, &d.Calls[j]}
			for _, f := range c.call.Functions {
				index.functions[f] = c
			}
			for _, p := range c.call.Packages {
				for _, m := range c.call.Methods {
					index.methods[p+"."+m] = append(index.methods[p+"."+m], c)
				}
			}
		}
		for kind, patterns := range map[string][]string{"options": d.Options, "rewriters": d.Rewriters, "namers": d.Namers, "nullable": d.Nullable, "null_wrappers": d.NullWrappers} {
			index.patterns[kind] = append(index.patterns[kind], patterns...)
		}
	}
	return index
})

func callOf(fn *types.Func) driverCall {
	if fn.Pkg() == nil {
		return driverCall{}
	}
	name := qualified(fn)
	candidates := index().methods[name]
	recv := fn.Signature().Recv()
	if recv != nil {
		t := recv.Type()
		if p, ok := t.(*types.Pointer); ok {
			t = p.Elem()
		}
		if n, ok := types.Unalias(t).(*types.Named); ok {
			if i := slices.IndexFunc(candidates, func(c driverCall) bool { return c.call.Type == n.Obj().Name() }); i >= 0 {
				return candidates[i]
			}
		}
	} else if c, ok := index().functions[name]; ok {
		return c
	}
	if i := slices.IndexFunc(candidates, func(c driverCall) bool { return c.call.Type == "" }); i >= 0 {
		return candidates[i]
	}
	return driverCall{}
}

func takesQuery(fn *types.Func) bool {
	return callOf(fn).call != nil
}

func matches(kind, path, name string) bool {
	return qualifies(index().patterns[kind], path+"."+name)
}

func qualified(obj types.Object) string {
	if obj == nil || obj.Pkg() == nil {
		return ""
	}
	return obj.Pkg().Path() + "." + obj.Name()
}

func qualifies(patterns []string, qualified string) bool {
	return slices.ContainsFunc(patterns, func(pattern string) bool {
		if prefix, ok := strings.CutSuffix(pattern, "*"); ok {
			return strings.HasPrefix(qualified, prefix)
		}
		return qualified == pattern
	})
}

func namedIn(kind string, t types.Type) bool {
	n, ok := types.Unalias(t).(*types.Named)
	return ok && n.Obj().Pkg() != nil && matches(kind, n.Obj().Pkg().Path(), n.Obj().Name())
}
