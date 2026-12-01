package fixes

import (
	"github.com/jirikuncar/sqlty/go"

	"example.com/testdata/fixes/rows"
)

type contact struct {
	Name  string
	Email *string
}

var Contacts = sqlty.SQL[contact, sqlty.NoParams](`SELECT name, email FROM users`) // want "\\[nullable-mismatch\\]" "\\[redundant-optional\\]"

var Again = sqlty.SQL[contact, sqlty.NoParams]("SELECT name, email FROM users") // want "\\[nullable-mismatch\\]" "\\[redundant-optional\\]"

type Exported struct {
	Name string
}

var Public = sqlty.SQL[Exported, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.Exported\\.Name"

type pairs struct {
	Name, Nick string
}

var Pair = sqlty.SQL[pairs, sqlty.NoParams](`SELECT name, name AS nick FROM users`) // want "pairs\\.Name is string" "pairs\\.Nick is string"

var Scalar = sqlty.SQL[string, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but R is string"

var Raw = sqlty.SQL[string, sqlty.NoParams](`SELECT emial FROM users`) // want "\\[unknown-column\\] column `emial`"

var Quoted = sqlty.SQL[string, sqlty.NoParams]("SELECT email FROM userz") // want "\\[unknown-table\\] table `userz`"

var Escaped = sqlty.SQL[string, sqlty.NoParams]("SELECT emial FROM users\t") // want "\\[unknown-column\\] column `emial`"

type shared struct {
	Name string
}

var Nullable = sqlty.SQL[shared, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.shared\\.Name"

var NotNull = sqlty.SQL[shared, sqlty.NoParams](`SELECT coalesce(name, '') AS name FROM users`)

var Joined = sqlty.SQL[split, sqlty.NoParams](`SELECT email AS name FROM users`)

type read struct {
	Name string
}

func Greet(r read) string { return "hello " + r.Name }

var Named = sqlty.SQL[read, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.read\\.Name"

type positional struct {
	Name string
}

var Default = positional{"nobody"}

var Listed = sqlty.SQL[positional, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.positional\\.Name"

type gen[T any] struct {
	Name T
}

var Generic = sqlty.SQL[gen[string], sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.gen\\[string\\]\\.Name"

var Remote = sqlty.SQL[rows.Remote, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but rows\\.Remote\\.Name"

var Far = sqlty.SQL[elsewhere, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.elsewhere\\.Name"
