package fixes

import (
	"context"

	"github.com/jackc/pgx/v5"

	"github.com/jirikuncar/sqlty/go"
	"github.com/jirikuncar/sqlty/go/pgxq"

	"example.com/testdata/fixes/rows"
)

type contact struct {
	Name  string
	Email *string
}

var contacts = sqlty.SQL[contact, sqlty.NoParams](`SELECT name, email FROM users`) // want "\\[nullable-mismatch\\]" "\\[redundant-optional\\]"

var again = sqlty.SQL[contact, sqlty.NoParams]("SELECT name, email FROM users") // want "\\[nullable-mismatch\\]" "\\[redundant-optional\\]"

type Exported struct {
	Name string
}

var Public = sqlty.SQL[Exported, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.Exported\\.Name"

type pairs struct {
	Name, Nick string
}

var pair = sqlty.SQL[pairs, sqlty.NoParams](`SELECT name, name AS nick FROM users`) // want "pairs\\.Name is string" "pairs\\.Nick is string"

var scalar = sqlty.SQL[string, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but R is string"

var raw = sqlty.SQL[string, sqlty.NoParams](`SELECT emial FROM users`) // want "\\[unknown-column\\] column `emial`"

var quoted = sqlty.SQL[string, sqlty.NoParams]("SELECT email FROM userz") // want "\\[unknown-table\\] table `userz`"

var escaped = sqlty.SQL[string, sqlty.NoParams]("SELECT emial FROM users\t") // want "\\[unknown-column\\] column `emial`"

type shared struct {
	Name string
}

var nullable = sqlty.SQL[shared, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.shared\\.Name"

var notNull = sqlty.SQL[shared, sqlty.NoParams](`SELECT coalesce(name, '') AS name FROM users`)

var joined = sqlty.SQL[split, sqlty.NoParams](`SELECT email AS name FROM users`)

type read struct {
	Name string
}

func greet(ctx context.Context, conn *pgx.Conn) string {
	r, _ := pgxq.One(ctx, conn, named)
	return "hello " + r.Name
}

var named = sqlty.SQL[read, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.read\\.Name"

type positional struct {
	Name string
}

var nobody = []positional{{"nobody"}}

var listed = sqlty.SQL[positional, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.positional\\.Name"

type gen[T any] struct {
	Name T
}

var generic = sqlty.SQL[gen[string], sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.gen\\[string\\]\\.Name"

var remote = sqlty.SQL[rows.Remote, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but rows\\.Remote\\.Name"

var far = sqlty.SQL[elsewhere, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.elsewhere\\.Name"
