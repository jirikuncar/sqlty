package databasesql

import (
	"context"
	"database/sql"

	"github.com/jirikuncar/sqlty/go"
)

type User struct {
	ID    int64
	Email string
	Name  sql.NullString
}

var GetUser = sqlty.SQL[User, func(id int64)](`SELECT id, email, name FROM users WHERE id = $1`)

var Rename = sqlty.SQL[sqlty.NoRows, func(name string, id int64)](`UPDATE users SET name = $1 WHERE id = $2`)

var Count = sqlty.SQL[int64, sqlty.NoParams](`SELECT count(*) FROM users`)

func Use(ctx context.Context, db *sql.DB, tx *sql.Tx, conn *sql.Conn) {
	_, _ = db.Query(string(GetUser), 1)
	_, _ = db.QueryContext(ctx, string(GetUser), "1") // want "\\[param-type-mismatch\\] argument `id` is string, but func\\(id int64\\) expects int64"
	_ = db.QueryRow(string(GetUser))                  // want "\\[param-count-mismatch\\] func\\(id int64\\) takes 1 arguments, 0 given"
	_ = tx.QueryRowContext(ctx, string(GetUser), 1)
	_, _ = tx.Exec(string(Rename), "ada", 1)
	_, _ = conn.ExecContext(ctx, string(Rename), 1, "ada") // want "argument `name` is int, but func\\(name string, id int64\\) expects string" "argument `id` is string, but func\\(name string, id int64\\) expects int64"
	_, _ = db.Exec(string(Rename), sql.Named("name", "ada"), sql.Named("id", 1))
	_, _ = db.Exec(string(Rename), sql.Named("id", 1), sql.Named("name", "ada"))                        // want "`id` is int, but func\\(name string, id int64\\) expects string" "`name` is string, but func\\(name string, id int64\\) expects int64"
	_, _ = db.Exec(string(Rename), sql.Named("name", "ada"))                                            // want "query takes 2 parameters, 1 given"
	_, _ = db.Exec("SELECT id FROM users WHERE email = $1", sql.Named("email", "a"), sql.Named("x", 1)) // want "query takes 1 parameters, 2 given"
	_, _ = db.Exec(string(Count), "extra")                                                              // want "sqlty\\.NoParams takes 0 arguments, 1 given"
	_, _ = db.Exec("SELECT 1", 1)                                                                       // want "query takes 0 parameters, 1 given"
}

func Prepared(ctx context.Context, db *sql.DB, tx *sql.Tx) {
	stmt, _ := db.PrepareContext(ctx, string(GetUser))
	_, _ = stmt.Query(1)
	_ = stmt.QueryRowContext(ctx, "1") // want "argument `id` is string, but func\\(id int64\\) expects int64"
	rename, _ := tx.Prepare(string(Rename))
	_, _ = rename.ExecContext(ctx, "ada") // want "func\\(name string, id int64\\) takes 2 arguments, 1 given"
	plain, _ := db.Prepare("SELECT 1")
	_, _ = plain.Exec(1) // want "query takes 0 parameters, 1 given"
	_, _ = plain.Exec()
	twice, _ := db.Prepare(string(GetUser))
	twice, _ = db.Prepare(string(Rename))
	_, _ = twice.Exec(1)
	var held struct{ stmt *sql.Stmt }
	held.stmt, _ = db.Prepare(string(Count))
	_, _ = held.stmt.Exec(1)
	var declared, _ = db.Prepare(string(Count))
	_, _ = declared.Exec(1) // want "sqlty\\.NoParams takes 0 arguments, 1 given"
	var later *sql.Stmt
	later, _ = db.Prepare(string(Count))
	_, _ = later.Exec(1) // want "sqlty\\.NoParams takes 0 arguments, 1 given"
	replaced, _ := db.Prepare(string(GetUser))
	replaced = plain
	_, _ = replaced.Exec("ada", 1)
	shared, _ := db.Prepare(string(GetUser))
	keep(&shared)
	_, _ = shared.Exec("ada", 1)
	for _, ranged := range []*sql.Stmt{plain} {
		ranged, _ = db.Prepare(string(GetUser))
		_, _ = ranged.Exec("ada", 1)
	}
	_, _ = global.Exec("ada", 1)
	stmts := map[string]*sql.Stmt{}
	stmts["user"], _ = db.Prepare(string(GetUser))
	_, _ = stmts["user"].Exec("1")
	n := 0
	n, _ = 1, 2
	_ = n
	_, _ = db.Prepare(string(GetUser))
}

var global, _ = sql.OpenDB(nil).Prepare(string(GetUser))

func keep(**sql.Stmt) {}

type store struct{ stmt *sql.Stmt }

func (s *store) users(db *sql.DB) { s.stmt, _ = db.Prepare(string(GetUser)) }

func (s *store) rename() { _, _ = s.stmt.Exec("ada", 1) }

func (s *store) renames(db *sql.DB) { s.stmt, _ = db.Prepare(string(Rename)) }

type Row struct {
	Email string
	Name  *string
}

var ListRows = sqlty.SQL[Row, sqlty.NoParams](`SELECT email, name FROM users`)
