package in

import (
	"database/sql/driver"
	"encoding/json"

	"github.com/jmoiron/sqlx"

	"github.com/jirikuncar/sqlty/go"
)

type User struct {
	ID    int64
	Email string
}

type Short struct{ ID int32 }

type List []int64

type Joined []string

func (Joined) Value() (driver.Value, error) { return "", nil }

var ListUsers = sqlty.SQL[User, func(ids []int64)](`SELECT id, email FROM users WHERE id = ANY($1)`)

var GetUser = sqlty.SQL[User, func(id int64)](`SELECT id, email FROM users WHERE id = $1`)

func In(db *sqlx.DB, ids []int64, list List, joined Joined, raw []byte, doc json.RawMessage, anything any, args []any) {
	_, _, _ = sqlx.In(`SELECT id FROM users WHERE id IN (?) AND name = ?`, ids, "ada")
	_, _, _ = sqlx.In(`SELECT id FROM nope WHERE id IN (?)`, ids)               // want "\\[unknown-table\\]"
	_, _, _ = sqlx.In(`SELECT id FROM users WHERE id = ?`, ids)                 // want "\\[param-count-mismatch\\] `ids` expands to a list, so its `\\?` must be in a list: write IN \\(\\?\\)"
	_, _, _ = sqlx.In(`SELECT id FROM users WHERE id = ANY(?)`, list)           // want "`list` expands to a list"
	_, _, _ = sqlx.In(`SELECT id FROM users WHERE id IN (?)`, &ids)             // want "\\[param-type-mismatch\\] `&ids` is \\*\\[\\]int64, and sqlx\\.In panics on a pointer to a slice: pass the slice"
	_, _, _ = sqlx.In(`SELECT id FROM users WHERE id IN (?) AND name = ?`, ids) // want "query takes 2 parameters, 1 given"
	_, _, _ = sqlx.In(`SELECT id FROM users WHERE id IN (?) AND name = ?`, args...)
	_, _, _ = sqlx.In(`SELECT id FROM users WHERE name = ? AND email = ? AND id = ?`, joined, raw, anything)
	_, _, _ = sqlx.In(`UPDATE kinds SET doc = ? WHERE raw = ?`, doc, &raw) // want "`doc` expands to a list"
	_, _, _ = sqlx.In(`INSERT INTO users (id, email) VALUES (?)`, args)
	_, _, _ = sqlx.In(`INSERT INTO users VALUES (?)`, args)
	_, _, _ = sqlx.In(`SELECT id FROM users WHERE (id::text, email) IN (VALUES (?))`, []any{"1", "a@b"})
	_, _, _ = sqlx.In(`WITH v(a, b) AS (VALUES (?)) SELECT b FROM v`, []any{"q", "z"})
	_, _, _ = sqlx.In(`SELECT v.b FROM (VALUES (?)) AS v(a, b)`, []any{"q", "z"})
	_, _, _ = sqlx.In(`SELECT id FROM users WHERE id IN (?::bigint)`, ids)
	_, _, _ = sqlx.In(string(ListUsers), 1, 2)
	var q string
	var users []User
	run := func() { _ = db.Select(&users, q, args...) }
	q, args, _ = sqlx.In(`INSERT INTO users (id, email) VALUES (?) RETURNING id, email`, args)
	run()
}

func Result(db *sqlx.DB, tx *sqlx.Tx, ids []int64, where string, again bool) {
	var users []User
	var shorts []Short
	q, args, _ := sqlx.In(`SELECT id, email FROM users WHERE id IN (?)`, ids)
	_ = db.Select(&users, db.Rebind(q), args...)
	q = db.Rebind(q)
	_ = db.Select(&users, q, args...)
	_ = db.Select(&shorts, q, args...) // want "column `id` is BIGINT in PostgreSQL, but in\\.Short\\.ID is int32" "column `email` has no field in in\\.Short, as sqlx names fields \\(`fieldname`\\)"
	_, _ = db.Exec(q, args...)
	bound := tx.Rebind(q)
	other := bound
	_ = tx.Select(&shorts, sqlx.Rebind(sqlx.DOLLAR, other), args...) // want "Short\\.ID is int32" "column `email` has no field"
	typed, args, _ := sqlx.In(string(ListUsers), ids)
	_ = db.Select(&shorts, typed, args...) // want "Short\\.ID is int32" "column `email` has no field"
	stmt, _ := db.Preparex(db.Rebind(q))
	_ = stmt.Select(&shorts, args...) // want "Short\\.ID is int32" "column `email` has no field"
	var either string
	if again {
		either, args, _ = sqlx.In(`SELECT id, email FROM users WHERE id IN (?)`, ids)
	} else {
		either, args, _ = sqlx.In(`SELECT id FROM users WHERE id NOT IN (?)`, ids)
	}
	_ = db.Select(&shorts, either, args...)
	dynamic, args, _ := sqlx.In("SELECT id FROM users WHERE "+where, ids) // want "\\[dynamic-query\\]"
	_ = db.Select(&shorts, dynamic, args...)
	mixed, args, _ := sqlx.In(`SELECT id FROM users WHERE id IN (?)`, ids)
	mixed += where
	_ = db.Select(&shorts, mixed, args...) // want "\\[dynamic-query\\]"
	replaced, args, _ := sqlx.In(`SELECT id FROM users WHERE id IN (?)`, ids)
	replaced = db.Rebind("SELECT id FROM users")
	_ = db.Select(&shorts, replaced, args...) // want "\\[dynamic-query\\]"
}

func Rebind(db *sqlx.DB, where string) {
	var user User
	var short Short
	_ = db.Get(&user, db.Rebind("SELECT id, email FROM users WHERE id = ?"), 1)
	_ = db.Get(&user, db.Rebind("SELECT id FROM nope WHERE id = ?"), 1)      // want "\\[unknown-table\\] table `nope` is not defined"
	_ = db.Get(&user, db.Rebind("SELECT id, email FROM users WHERE id = ?")) // want "query takes 1 parameters, 0 given"
	_ = db.Get(&short, db.Rebind(string(GetUser)), "1")                      // want "argument `id` is string" "Short\\.ID is int32" "column `email` has no field"
	q := db.Rebind("SELECT id FROM nope WHERE id = ?")                       // want "\\[unknown-table\\]"
	_, _ = db.Exec(q, 1)
	_, _ = db.Exec(q, 1, 2)                       // want "query takes 1 parameters, 2 given"
	_ = db.Get(&user, db.Rebind("SELECT "+where)) // want "\\[dynamic-query\\]"
	local := "SELECT id FROM users"
	_ = db.Get(&user, local) // want "\\[dynamic-query\\]"
	a, b := "", ""
	a = db.Rebind(b)
	b = db.Rebind(a)
	_ = db.Get(&user, a) // want "\\[dynamic-query\\]"
	_ = db.Rebind(where)
}

func Rebound(db *sqlx.DB, ids []int64) {
	var users []User
	q, args, _ := sqlx.In(`SELECT id, email FROM users WHERE id IN (?)`, ids)
	bound := db.Rebind(q)
	q = bound
	_ = db.Select(&users, q, args...)
	_ = db.Select(&users, bound, args...)
	p, args, _ := sqlx.In(`SELECT id, email FROM users WHERE id IN (?)`, ids)
	p = (db.Rebind(p))
	_ = db.Select(&users, p, args...)
	var a, b string
	a, b = b, a
	_ = db.Select(&users, a) // want "\\[dynamic-query\\]"
}
