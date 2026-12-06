package sqlxscany

import (
	"context"
	"database/sql"

	"github.com/georgysavva/scany/v2/pgxscan"
	"github.com/georgysavva/scany/v2/sqlscan"
	"github.com/jackc/pgx/v5/pgxpool"
	"github.com/jmoiron/sqlx"

	"github.com/jirikuncar/sqlty/go"
)

type User struct {
	ID        int64
	Email     string
	CreatedAt string `db:"created_at"`
}

var GetUser = sqlty.SQL[User, func(id int64)](`SELECT id, email, created_at::text AS created_at FROM users WHERE id = $1`)

type Untagged struct {
	ID        int64
	Email     string
	CreatedAt string
}

var GetUntagged = sqlty.SQL[Untagged, func(id int64)](`SELECT id, email, created_at::text AS created_at FROM users WHERE id = $1`)

type Short struct {
	ID int32
}

var Count = sqlty.SQL[int64, sqlty.NoParams](`SELECT count(*) FROM users`)

var Rename = sqlty.SQL[sqlty.NoRows, func(name *string, id int64)](`UPDATE users SET name = :name WHERE id = :id`)

type Renamed struct {
	ID   int64
	Name *string
}

type WrongName struct {
	ID   string
	Nick *string `db:"nick"`
}

func Sqlx(ctx context.Context, db *sqlx.DB, tx *sqlx.Tx) {
	var u User
	_ = db.Get(&u, string(GetUser), 1)
	_ = db.GetContext(ctx, &u, string(GetUser), "1") // want "argument `id` is string, but func\\(id int64\\) expects int64"
	var us []User
	_ = tx.Select(&us, string(GetUser), 1)
	var ups []*User
	_ = sqlx.SelectContext(ctx, db, &ups, string(GetUser), 1)
	var un Untagged
	_ = db.Get(&un, string(GetUntagged), 1) // want "\\[column-name-mismatch\\] column `created_at` has no field in sqlxscany\\.Untagged, as sqlx names fields \\(`fieldname`\\)"
	var short Short
	_ = sqlx.Get(db, &short, string(GetUser), 1) // want "column `id` is BIGINT in PostgreSQL, but sqlxscany\\.Short\\.ID is int32: use int64 or int in Go" "column `email` has no field in sqlxscany\\.Short" "column `created_at` has no field in sqlxscany\\.Short"
	var n int64
	_ = db.Get(&n, string(Count))
	var n32 int32
	_ = db.Get(&n32, string(Count)) // want "column `count` is BIGINT in PostgreSQL, but int32 is int32: use int64 or int in Go"
	var pair int64
	_ = db.Get(&pair, string(GetUser), 1) // want "\\[column-count-mismatch\\] query returns 3 columns, but sqlx scans one value into int64"
	var anything any
	_ = db.Get(&anything, string(GetUser), 1)
	_ = db.Get(u, string(GetUser), 1)
	_, _ = db.Queryx(string(GetUser), 1, 2) // want "func\\(id int64\\) takes 1 arguments, 2 given"
	_ = db.QueryRowx(string(GetUser), 1)
	db.MustExec(string(Count))
	_, _ = db.NamedExec(string(Rename), Renamed{ID: 1})
	_, _ = db.NamedExecContext(ctx, string(Rename), &[]Renamed{{ID: 1}})
	_, _ = tx.NamedQuery(string(Rename), WrongName{}) // want "\\[param-count-mismatch\\] `:name` is not in the fields of sqlxscany\\.WrongName" "\\[param-type-mismatch\\] `:id` is string, but func\\(name \\*string, id int64\\) expects int64"
	_, _ = sqlx.NamedExec(db, string(Rename), map[string]any{"name": nil, "id": 1})
	_, _ = db.NamedExec(string(Rename), map[string]any{"id": 1}) // want "`:name` is not in the keys of the map"
	_, _ = db.NamedExec(string(Rename), map[string]any{"name": nil, "id": "1"}) // want "`:id` is string, but func\\(name \\*string, id int64\\) expects int64"
	key := "id"
	_, _ = db.NamedExec(string(Rename), map[string]any{key: 1, "name": nil})
	_, _ = db.NamedExec(string(Rename), 1)
	args := map[string]any{}
	_, _ = db.NamedExec(string(Rename), args)
	_, _ = db.NamedExec(string(Count), Renamed{})
	_, _ = db.NamedExec(string(GetUser), Renamed{})
	_ = db.Get(&u, sqlx.Rebind(sqlx.DOLLAR, "SELECT 1"))
}

func Scany(ctx context.Context, pool *pgxpool.Pool, db *sql.DB) {
	var un Untagged
	_ = pgxscan.Get(ctx, pool, &un, string(GetUntagged), 1)
	var u User
	_ = sqlscan.Get(ctx, db, &u, string(GetUser), 1)
	var shorts []Short
	_ = pgxscan.Select(ctx, pool, &shorts, string(GetUser), "1") // want "argument `id` is string" "Short\\.ID is int32" "column `email` has no field in sqlxscany\\.Short, as scany names fields \\(`field_name`\\)" "column `created_at` has no field in sqlxscany\\.Short, as scany names fields"
	_ = sqlscan.Select(ctx, db, &shorts, string(Rename), nil, 1)
	_ = sqlscan.Select(ctx, db, &shorts, string(Everything))
}

var Everything = sqlty.SQL[Short, sqlty.NoParams](`SELECT * FROM nowhere`) // want "\\[unknown-table\\]"

func Given(db *sqlx.DB, q sqlty.SQL[User, func(id int64)]) {
	var u Short
	_ = db.Get(&u, string(q), 1)
}
