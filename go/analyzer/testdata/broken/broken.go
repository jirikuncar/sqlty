package broken

import (
	"context"

	"github.com/jackc/pgx/v5"

	"github.com/jirikuncar/sqlty/go"
	"github.com/jirikuncar/sqlty/go/pgxq"
)

type User struct {
	ID    int32  // want "\\[column-type-mismatch\\] column `id` is BIGINT, but broken\\.User\\.ID is int32: use int64 or int"
	Email string // want "\\[column-name-mismatch\\] broken\\.User\\.Email matches no column of the query \\(looked for `email`\\)"
	Nick  string // want "\\[nullable-mismatch\\] column `nick` can be NULL, but broken\\.User\\.Nick is string: use \\*string"
}

var GetUser = sqlty.SQL[User, func(id string)](`SELECT id, emial, name AS nick FROM users WHERE id = $1`) // want "\\[column-name-mismatch\\] column `emial` has no field in broken\\.User" "\\[param-type-mismatch\\] parameter \\$1 is BIGINT, but `id` in P is string: use int64 or int" "\\[unknown-column\\] column `emial` does not exist in `users`; did you mean `email`\\?"

type Owner struct {
	Email *string // want "\\[redundant-optional\\] column `email` is never NULL: broken\\.Owner\\.Email can be string"
}

var ListOwners = sqlty.SQL[Owner, sqlty.NoParams]("SELECT email FROM users")

var Rename = sqlty.SQL[User, func(name string, id int64)]("UPDATE users SET name = $1 WHERE id = $2") // want "\\[column-count-mismatch\\] statement returns no rows: use sqlty\\.NoRows for broken\\.User"

var Delete = sqlty.SQL[sqlty.NoRows, func()]("DELETE FROM users WHERE id = $1") // want "\\[param-count-mismatch\\] query takes 1 parameters, but P func\\(\\) has 0"

var Wrapped = sqlty.SQL[sqlty.NoRows, int]("DELETE FROM users") // want "\\[params-type-mismatch\\] P of sqlty\\.SQL is int, not a func type such as func\\(id int64\\)"

var Counted = sqlty.SQL[sqlty.NoRows, sqlty.NoParams]("SELECT 1") // want "\\[column-count-mismatch\\] query returns 1 columns, but its row type is sqlty\\.NoRows"

func Dynamic(table string) sqlty.SQL[User, sqlty.NoParams] {
	return sqlty.SQL[User, sqlty.NoParams]("SELECT * FROM " + table) // want "\\[dynamic-query\\] query is not a constant string, so it is not checked"
}

func Use(ctx context.Context, conn *pgx.Conn) {
	_, _ = pgxq.One(ctx, conn, GetUser, 42)         // want "\\[param-type-mismatch\\] argument `id` is int, but func\\(id string\\) expects string"
	_, _ = pgxq.All(ctx, conn, ListOwners, "extra") // want "\\[param-count-mismatch\\] sqlty\\.NoParams takes 0 arguments, 1 given"
	_, _ = pgxq.Exec(ctx, conn, Delete, []any{1}...)
}
