package analyzer_test

import (
	"go/token"
	"go/types"
	"reflect"
	"slices"
	"strconv"
	"testing"

	"github.com/jackc/pgx/v5"

	"github.com/jirikuncar/sqlty/go/analyzer"
)

type ID int

type Inner struct{}

var structArgTags = []string{"", `db:""`, `db:"-"`, `db:"a"`, `db:"b"`, `db:"a,omitempty"`, `db:"-,"`, `db:",x"`, `json:"a"`, `db:"F0"`}

func FuzzStructArgs(f *testing.F) {
	f.Add([]byte{0, 0, 3, 1, 4, 4}, false)
	f.Add([]byte{2, 1, 3, 5, 6, 3, 9, 7, 2, 8}, true)
	f.Add([]byte{0, 1, 1, 2, 6, 0, 7, 3}, false)
	f.Add([]byte{12, 3, 16, 0}, true)
	pkg := types.NewPackage("p", "p")
	id := types.NewNamed(types.NewTypeName(token.NoPos, pkg, "ID", nil), types.Typ[types.Int], nil)
	inner := types.NewNamed(types.NewTypeName(token.NoPos, pkg, "Inner", nil), types.NewStruct(nil, nil), nil)
	kinds := []struct {
		reflect reflect.Type
		types   types.Type
	}{
		{reflect.TypeFor[int](), types.Typ[types.Int]},
		{reflect.TypeFor[ID](), id},
		{reflect.TypeFor[*ID](), types.NewPointer(id)},
		{reflect.TypeFor[Inner](), inner},
		{reflect.TypeFor[*Inner](), types.NewPointer(inner)},
	}
	f.Fuzz(func(t *testing.T, spec []byte, pointer bool) {
		var fields []reflect.StructField
		var vars []*types.Var
		var tags []string
		for i := 0; i+1 < len(spec) && len(fields) < 8; i += 2 {
			kind := kinds[int(spec[i]>>2)%len(kinds)]
			tag := structArgTags[int(spec[i+1])%len(structArgTags)]
			field := reflect.StructField{Name: "F" + strconv.Itoa(i), Type: kind.reflect, Tag: reflect.StructTag(tag)}
			switch spec[i] & 3 {
			case 1:
				field.Name, field.PkgPath = "f"+strconv.Itoa(i), "p"
			case 2:
				if kind.reflect.Kind() == reflect.Int {
					continue
				}
				field.Name, field.Anonymous = kind.reflect.Name(), true
				if field.Name == "" {
					field.Name = kind.reflect.Elem().Name()
				}
			}
			if slices.ContainsFunc(fields, func(f reflect.StructField) bool { return f.Name == field.Name }) {
				continue
			}
			fields = append(fields, field)
			vars = append(vars, types.NewField(token.NoPos, pkg, field.Name, kind.types, field.Anonymous))
			tags = append(tags, tag)
		}
		value := reflect.New(reflect.StructOf(fields))
		var st types.Type = types.NewStruct(vars, tags)
		if !pointer {
			value = value.Elem()
		} else {
			st = types.NewPointer(st)
		}
		want, ok := pgx.StructArgs(value.Interface()).(pgx.NamedArgs)
		got := analyzer.StructArgNames(st)
		if ok != (got != nil) || len(want) != len(got) {
			t.Fatalf("%v: pgx %v, analyzer %v", value.Type(), want, got)
		}
		for _, name := range got {
			if _, found := want[name]; !found {
				t.Fatalf("%v: pgx %v, analyzer %v", value.Type(), want, got)
			}
		}
	})
}
