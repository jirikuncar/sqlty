package exposed

import "github.com/jirikuncar/sqlty/go"

type viaVar struct{ Name string }

var Exported = sqlty.SQL[viaVar, sqlty.NoParams](`SELECT name FROM users`) // want "viaVar\\.Name is string"

type viaPointer struct{ Name string }

var pointer = sqlty.SQL[viaPointer, sqlty.NoParams](`SELECT name FROM users`) // want "viaPointer\\.Name is string"

var Pointer *sqlty.SQL[viaPointer, sqlty.NoParams]

type viaSlice struct{ Name string }

var slice = sqlty.SQL[viaSlice, sqlty.NoParams](`SELECT name FROM users`) // want "viaSlice\\.Name is string"

func Slice() []sqlty.SQL[viaSlice, sqlty.NoParams] { return nil }

type viaArray struct{ Name string }

var array = sqlty.SQL[viaArray, sqlty.NoParams](`SELECT name FROM users`) // want "viaArray\\.Name is string"

var Array [1]sqlty.SQL[viaArray, sqlty.NoParams]

type viaChan struct{ Name string }

var channel = sqlty.SQL[viaChan, sqlty.NoParams](`SELECT name FROM users`) // want "viaChan\\.Name is string"

var Chan chan sqlty.SQL[viaChan, sqlty.NoParams]

type viaKey struct{ Name string }

var key = sqlty.SQL[viaKey, sqlty.NoParams](`SELECT name FROM users`) // want "viaKey\\.Name is string"

var Map map[sqlty.SQL[viaKey, sqlty.NoParams]]bool

type viaField struct{ Name string }

var field = sqlty.SQL[viaField, sqlty.NoParams](`SELECT name FROM users`) // want "viaField\\.Name is string"

type viaPrivate struct{ Name string }

var private = sqlty.SQL[viaPrivate, sqlty.NoParams](`SELECT name FROM users`) // want "viaPrivate\\.Name is string"

type Holder struct {
	Field   sqlty.SQL[viaField, sqlty.NoParams]
	private sqlty.SQL[viaPrivate, sqlty.NoParams]
}

type viaMethod struct{ Name string }

var method = sqlty.SQL[viaMethod, sqlty.NoParams](`SELECT name FROM users`) // want "viaMethod\\.Name is string"

func (Holder) Method() sqlty.SQL[viaMethod, sqlty.NoParams] { return method }

func (Holder) hidden() sqlty.SQL[viaPrivate, sqlty.NoParams] { return private }

type viaInterface struct{ Name string }

var iface = sqlty.SQL[viaInterface, sqlty.NoParams](`SELECT name FROM users`) // want "viaInterface\\.Name is string"

type Getter interface {
	Get() sqlty.SQL[viaInterface, sqlty.NoParams]
	hidden() sqlty.SQL[viaPrivate, sqlty.NoParams]
}

var typo = sqlty.SQL[int64, sqlty.NoParams](`SELECT idd FROM users`) // want "\\[unknown-column\\]"
