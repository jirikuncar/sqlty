package prepared

import (
	"context"
	"database/sql"

	"github.com/jmoiron/sqlx"

	"github.com/jirikuncar/sqlty/go"
)

type User struct {
	ID    int64
	Email string
}

type Short struct{ ID int32 }

type Renamed struct {
	ID   int64
	Name *string
}

type WrongName struct {
	ID   string
	Nick *string `db:"nick"`
}

var GetUser = sqlty.SQL[User, func(id int64)](`SELECT id, email FROM users WHERE id = $1`)

var Rename = sqlty.SQL[sqlty.NoRows, func(name *string, id int64)](`UPDATE users SET name = :name WHERE id = :id`)

var Found = sqlty.SQL[User, func(id int64)](`SELECT id, email FROM users WHERE id = :id`)

var Deleted = sqlty.SQL[sqlty.NoRows, func(id int64)](`DELETE FROM users WHERE id = @id`)

var Tagged = sqlty.SQL[User, func(tags []string)](`SELECT u.id, u.email FROM users u JOIN kinds k ON k.small = u.id WHERE k.tags @> $1`)

const byID = `SELECT id, email FROM users WHERE id = $1`

func Typed(ctx context.Context, db *sqlx.DB, tx *sqlx.Tx) {
	var user User
	var short Short
	var users []User
	stmt, _ := db.Preparex(string(GetUser))
	_ = stmt.Get(&user, 1)
	_ = stmt.GetContext(ctx, &short, "1") // want "argument `id` is string, but func\\(id int64\\) expects int64" "Short\\.ID is int32: use int64 or int in Go" "column `email` has no field in prepared\\.Short, as sqlx names fields \\(`fieldname`\\)"
	_ = stmt.Select(&users, 1)
	_ = stmt.SelectContext(ctx, &user, 1) // want "sqlx\\.Select scans rows into a slice, not prepared\\.User"
	_, _ = stmt.Queryx(1, 2)              // want "func\\(id int64\\) takes 1 arguments, 2 given"
	_, _ = stmt.Exec(1)
	stmt.MustExec("1") // want "argument `id` is string"
	_ = tx.Stmtx(stmt).Get(&user, 1)
	byFunction, _ := sqlx.Preparex(db, string(GetUser))
	_ = byFunction.Get(&user, 1)
	_ = tx.StmtxContext(ctx, stmt).Get(&user, "1") // want "argument `id` is string"
	args := []any{"1"}
	_ = stmt.Get(&user, args...)
	_ = stmt.Get(&short, args...) // want "Short\\.ID is int32" "column `email` has no field"
	_ = stmt.Get(pair())

	named, _ := db.PrepareNamed(string(Rename))
	_, _ = named.Exec(Renamed{ID: 1})
	_, _ = named.Exec(WrongName{}) // want "`:name` is not in the fields of prepared\\.WrongName, as sqlx names them \\(a `db` tag, else the lowercased name\\)" "`:id` is string, but func\\(name \\*string, id int64\\) expects int64"
	_, _ = named.ExecContext(ctx, map[string]any{"name": nil, "id": 1})
	_, _ = named.Queryx([]Renamed{{ID: 1}})                  // want "\\[param-type-mismatch\\] a prepared named statement binds one struct or map, not \\[\\]prepared\\.Renamed"
	_, _ = tx.NamedStmt(named).Exec(map[string]any{"id": 1}) // want "`:name` is not in the keys of the map"
	found, _ := tx.PrepareNamed(string(Found))
	_ = found.Get(&user, User{})
	_ = found.Get(&short, Short{})                      // want "Short\\.ID is int32" "column `email` has no field"
	_ = found.Select(&users, map[string]any{"id": "1"}) // want "`:id` is string"
	unnamed, _ := db.Preparex(string(Rename))           // want "the query has :name placeholders, which only sqlx's Named functions bind"
	_, _ = unnamed.Exec(nil, 1)
	at, _ := db.Preparex(string(Deleted)) // want "the query has @name placeholders, which only pgx's NamedArgs bind"
	_, _ = at.Exec(1)
	_ = at.Get(&user, 1)
	numbered, _ := db.PrepareNamed(string(GetUser)) // want "sqlx's Named functions bind :name placeholders, but the query numbers its parameters"
	_, _ = numbered.Exec(User{})
}

func Constant(ctx context.Context, raw *sql.DB, db *sqlx.DB, tx *sql.Tx, where string) {
	var user User
	var short Short
	stmt, _ := db.PreparexContext(ctx, "SELECT id FROM nope WHERE id = $1") // want "\\[unknown-table\\]"
	_, _ = stmt.Exec(1)
	_, _ = stmt.Exec(1, 2) // want "\\[param-count-mismatch\\] query takes 1 parameters, 2 given"
	plain, _ := raw.Prepare(byID)
	_, _ = plain.Exec(1)
	_ = plain.QueryRow() // want "query takes 1 parameters, 0 given"
	_ = tx.Stmt(plain).QueryRow(1)
	_ = tx.StmtContext(ctx, plain).QueryRow(1, 2)            // want "query takes 1 parameters, 2 given"
	_, _ = plain.Exec(sql.Named("id", 1), sql.Named("x", 1)) // want "query takes 1 parameters, 2 given"
	x, _ := db.Preparex(byID)
	_ = x.Get(&user, 1)
	_ = x.Get(&short, 1)                                         // want "Short\\.ID is int32" "column `email` has no field"
	styled, _ := db.Preparex("DELETE FROM users WHERE id = :id") // want "the query has :name placeholders, which only sqlx's Named functions bind"
	_, _ = styled.Exec(1)
	dynamic, _ := db.Preparex("SELECT id FROM users WHERE " + where) // want "\\[dynamic-query\\]"
	_ = dynamic.Get(&short, 1)
	named, _ := db.PrepareNamedContext(ctx, "SELECT id FROM users WHERE id = $1") // want "sqlx's Named functions bind :name placeholders"
	_ = named.Get(&short, User{})
}

type store struct{ stmt *sqlx.Stmt }

var global, _ = (&sqlx.DB{}).Preparex(string(GetUser))

func Unknown(db *sqlx.DB, given *sqlx.Stmt, s *store, again bool) {
	var short Short
	s.stmt, _ = db.Preparex(string(GetUser))
	_ = s.stmt.Get(&short, "1")
	_ = global.Get(&short, "1")
	_ = given.Get(&short, "1")
	given, _ = db.Preparex(string(GetUser))
	_ = given.Get(&short, "1")
	stmt, _ := db.Preparex(string(GetUser))
	alias := stmt
	_ = alias.Get(&short, "1")
	twice, _ := db.Preparex(string(GetUser))
	if again {
		twice, _ = db.Preparex(byID)
	}
	_ = twice.Get(&short, "1")
	differ, _ := db.Preparex(byID)
	if again {
		differ, _ = db.Preparex("SELECT id FROM users")
	}
	_ = differ.Get(&short, "1")
	alike, _ := db.Preparex(byID)
	if again {
		alike, _ = db.Preparex(byID)
	}
	_ = alike.Get(&short, 1, 2) // want "query takes 1 parameters, 2 given" "Short\\.ID is int32" "column `email` has no field"
	params, _ := db.Prepare(string(GetUser))
	if again {
		params, _ = db.Prepare(string(sqlty.SQL[int64, func(id int64)](`SELECT id FROM users WHERE id = $1`)))
	}
	_, _ = params.Exec("1") // want "argument `id` is string"
	made := &sqlx.Stmt{}
	_ = made.Get(&short, "1")
	_ = (*made).Get(&short, "1")
}

func pair() (any, any) { return nil, nil }

func Reassigned(db *sqlx.DB, tx *sql.Tx, txx *sqlx.Tx) {
	var short Short
	raw, _ := db.Prepare(string(GetUser))
	raw = tx.Stmt(raw)
	_, _ = raw.Exec("1") // want "argument `id` is string"
	stmt, _ := db.Preparex(string(GetUser))
	if txx != nil {
		stmt = txx.Stmtx(stmt)
	}
	_ = stmt.Get(&short, "1") // want "argument `id` is string" "Short\\.ID is int32" "column `email` has no field"
}

func Contained(db *sqlx.DB, args []any) {
	var user User
	var short Short
	stmt, _ := db.Preparex(string(Tagged))
	_ = stmt.Get(&user, args...)
	_ = stmt.Get(&short, args...) // want "Short\\.ID is int32" "column `email` has no field"
	_ = db.Get(&user, string(Deleted), args...)
}

func ConstantNamed(db *sqlx.DB) {
	stmt, _ := db.PrepareNamed(`UPDATE users SET name = :name WHERE id = :id`)
	_, _ = stmt.Exec(Renamed{ID: 1})
	_, _ = stmt.Exec([]Renamed{{ID: 1}}) // want "a prepared named statement binds one struct or map, not \\[\\]prepared\\.Renamed"
	_, _ = stmt.Exec(WrongName{})        // want "`:name` is not in the fields of prepared\\.WrongName"
}
