package broken

import (
	"context"
	"time"

	"github.com/jackc/pgx/v5"

	"github.com/jirikuncar/sqlty/go"
	"github.com/jirikuncar/sqlty/go/pgxq"
)

type User struct {
	ID    int32
	Email string
	Nick  string
}

var GetUser = sqlty.SQL[User, func(id string)](`SELECT id, emial, name AS nick FROM users WHERE id = $1`) // want "\\[column-type-mismatch\\] column `id` is BIGINT in PostgreSQL, but broken\\.User\\.ID is int32: use int64 or int in Go" "\\[column-name-mismatch\\] broken\\.User\\.Email matches no column of the query \\(looked for `email`\\)" "\\[nullable-mismatch\\] column `nick` can be NULL, but broken\\.User\\.Nick is string: use \\*string" "\\[column-name-mismatch\\] column `emial` has no field in broken\\.User" "\\[param-type-mismatch\\] parameter \\$1 is BIGINT in PostgreSQL, but `id` in P is string: use int64 or int in Go" "\\[unknown-column\\] column `emial` does not exist in `users`; did you mean `email`\\?"

type Owner struct {
	Email *string
}

var ListOwners = sqlty.SQL[Owner, sqlty.NoParams]("SELECT email FROM users") // want "\\[redundant-optional\\] column `email` is never NULL: broken\\.Owner\\.Email can be string"

var Unparsed = sqlty.SQL[Owner, func(id int64)]("SELEC email FROM users WHERE id = $1") // want "\\[unparsed-query\\] query does not parse"

var Unknown = sqlty.SQL[Owner, sqlty.NoParams]("SELECT * FROM nope") // want "\\[unknown-table\\]"

var Injected = sqlty.SQL[Owner, sqlty.NoParams]("SELECT * FROM \"t\r\n::warning::x\"") // want "\\[unknown-table\\] table `t\\\\r\\\\n::warning::x` is"

var Rename = sqlty.SQL[User, func(name string, id int64)]("UPDATE users SET name = $1 WHERE id = $2") // want "\\[row-type-without-rows\\] statement returns no rows: use sqlty\\.NoRows for broken\\.User"

var Delete = sqlty.SQL[sqlty.NoRows, func()]("DELETE FROM users WHERE id = $1") // want "\\[param-count-mismatch\\] query takes 1 parameters, but P func\\(\\) has 0"

var Wrapped = sqlty.SQL[sqlty.NoRows, int]("DELETE FROM users WHERE true") // want "\\[params-type-mismatch\\] P of sqlty\\.SQL is int, not a func type such as func\\(id int64\\)"

var Counted = sqlty.SQL[sqlty.NoRows, sqlty.NoParams]("SELECT 1") // want "\\[column-count-mismatch\\] query returns 1 columns, but its row type is sqlty\\.NoRows"

var Invalid = sqlty.SQL[sqlty.NoRows, sqlty.NoParams]("\xff") // want "\\[internal-error\\] .*invalid utf-8"

type Base struct {
	ID int64
}

type Profile struct {
	*Base
	Email     string `db:"mail"`
	CreatedAt time.Time
}

var GetProfile = sqlty.SQL[Profile, sqlty.NoParams]("SELECT email FROM users") // want "\\[column-name-mismatch\\] broken\\.Profile\\.Base matches no column of the query \\(looked for `base`\\)" "\\(looked for `mail`\\)" "\\(looked for `created_at`\\)" "column `email` has no field in broken\\.Profile"

var Implicit sqlty.SQL[Owner, sqlty.NoParams] = "SELECT nope FROM users" // want "\\[unknown-column\\] column `nope`" "column `nope` has no field" "Owner\\.Email matches no column"

const Constant sqlty.SQL[Owner, sqlty.NoParams] = "SELECT nope2 FROM users" // want "\\[unknown-column\\] column `nope2`" "column `nope2` has no field" "Owner\\.Email matches no column"

var Counted32 = sqlty.SQL[int32, sqlty.NoParams]("SELECT count(*) FROM users") // want "\\[column-type-mismatch\\] column `count` is BIGINT in PostgreSQL, but R is int32: use int64 or int in Go"

var Pair = sqlty.SQL[int64, sqlty.NoParams]("SELECT id, email FROM users") // want "\\[column-count-mismatch\\] query returns 2 columns, but its row type int64 is one value"

var Moments = sqlty.SQL[time.Time, sqlty.NoParams]("SELECT created_at, email FROM users") // want "query returns 2 columns, but its row type time\\.Time is one value"

// Account scans itself from a pgx.Row, which is no sql.Scanner: pgx reads it by name.
type Account struct {
	ID    int64
	Email string
}

func (a *Account) Scan(row pgx.Row) error { return row.Scan(&a.ID, &a.Email) }

var Accounts = sqlty.SQL[Account, sqlty.NoParams]("SELECT id, mail FROM users") // want "\\[unknown-column\\] column `mail`" "Account\\.Email matches no column" "column `mail` has no field"

type Extras struct {
	Feeling int
	Span    string
}

var ListExtras = sqlty.SQL[Extras, sqlty.NoParams]("SELECT feeling, span FROM extras") // want "column `feeling` is MOOD in PostgreSQL, but broken\\.Extras\\.Feeling is int: use string or \\[\\]byte in Go" "column `span` is INTERVAL in PostgreSQL, but broken\\.Extras\\.Span is string: use pgtype\\.Interval or time\\.Duration in Go"

type Address struct {
	Street string
	Zip    *string
}

type Short struct {
	Street *string
}

type Contact struct {
	Home Address
	Work Short
	Past []int
	Who  int
}

var GetContact = sqlty.SQL[Contact, sqlty.NoParams]("SELECT home, work, past, who FROM contacts") // want "\\[nullable-mismatch\\] column `home\\.street` can be NULL, but broken\\.Address\\.Street is string: use \\*string" "\\[column-type-mismatch\\] column `home\\.zip` is INT in PostgreSQL, but broken\\.Address\\.Zip is string: use int32 or int64 or int in Go" "\\[nullable-mismatch\\] column `work` can be NULL, but broken\\.Contact\\.Work is broken\\.Short: use \\*broken\\.Short" "\\[column-count-mismatch\\] composite ADDRESS has 2 fields, but broken\\.Short has 1 exported fields, scanned in order" "\\[column-type-mismatch\\] column `past` is ARRAY<ADDRESS> in PostgreSQL, but broken\\.Contact\\.Past is int: use a struct of its fields, string or \\[\\]byte in Go" "\\[column-type-mismatch\\] column `who` is PERSON in PostgreSQL, but broken\\.Contact\\.Who is int: use a struct of its fields, string or \\[\\]byte in Go"

func Dynamic(table string) sqlty.SQL[User, sqlty.NoParams] {
	return sqlty.SQL[User, sqlty.NoParams]("SELECT * FROM " + table) // want "\\[dynamic-query\\] query is not a constant string, so it is not checked"
}

func Use(ctx context.Context, conn *pgx.Conn) {
	_, _ = pgxq.One(ctx, conn, GetUser, 42)         // want "\\[param-type-mismatch\\] argument `id` is int, but func\\(id string\\) expects string"
	_, _ = pgxq.All(ctx, conn, ListOwners, "extra") // want "\\[param-count-mismatch\\] sqlty\\.NoParams takes 0 arguments, 1 given"
	_, _ = pgxq.Exec(ctx, conn, Delete, []any{1}...)
	_, _ = pgxq.Exec(ctx, conn, Wrapped)
	_, _ = pgxq.All[Owner, sqlty.NoParams](ctx, conn, "SELECT nope3 FROM users") // want "\\[unknown-column\\] column `nope3`" "column `nope3` has no field" "Owner\\.Email matches no column"
	_, _ = pgxq.All(ctx, conn, Constant)
	_, _ = conn.Query(ctx, string(GetUser), 42) // want "argument `id` is int, but func\\(id string\\) expects string"
	var b pgx.Batch
	var owners []Owner
	b.Queue(string(Rename), "x")                // want "func\\(name string, id int64\\) takes 2 arguments, 1 given"
	pgxq.QueueAll(&b, &owners, ListOwners, "x") // want "sqlty\\.NoParams takes 0 arguments, 1 given"
	_, _ = pgxq.One(ctx, conn, GetUser, 1.5)    // want "argument `id` is float64, but func\\(id string\\) expects string"
}

type Twice struct {
	Email string
	Mail  string `db:"email"`
}

var GetTwice = sqlty.SQL[Twice, sqlty.NoParams]("SELECT email FROM users") // want "\\[column-name-mismatch\\] broken\\.Twice\\.Email is never scanned: Mail, after it, also matches column `email`"

var Skipped = sqlty.SQL[sqlty.NoRows, func(name string, a, id int64)]("UPDATE users SET name = $1 WHERE id = $3") // want "\\[rejected-query\\] PostgreSQL rejects a query that skips parameter \\$2"
