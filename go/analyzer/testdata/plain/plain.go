package plain

import (
	"context"
	"database/sql"
	"fmt"

	"github.com/georgysavva/scany/v2/pgxscan"
	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
	"github.com/jmoiron/sqlx"

	"github.com/jirikuncar/sqlty/go"
)

var ByID = sqlty.SQL[sqlty.NoRows, func(id int64)]("DELETE FROM users WHERE id = $1")

const byEmail = "SELECT oops FROM users WHERE email = $1"

const marked = "--sql\nSELECT id FROM postz"

type User struct {
	ID    int64
	Email string
}

func DatabaseSQL(ctx context.Context, db *sql.DB, tx *sql.Tx, email string) {
	_, _ = db.Query("SELECT oops FROM users")                           // want "\\[unknown-column\\]"
	_ = db.QueryRowContext(ctx, "SELECT id FROM userz")                 // want "\\[unknown-table\\]"
	_, _ = tx.Exec("INSERT INTO posts (user_id, title) VALUES ($1)", 1) // want "\\[insert-value-count\\]"
	_, _ = db.Query("SELECT id FROM users WHERE id = $1")               // want "\\[param-count-mismatch\\] query takes 1 parameters, 0 given"
	_, _ = db.Query(byEmail, email)                                     // want "\\[unknown-column\\]"
	_, _ = db.Exec("DELETE FROM " + "userz WHERE id = 1")               // want "\\[unknown-table\\]"
	_, _ = db.Query(marked)                                             // want "\\[unknown-table\\]"
	_, _ = db.Query("SELECT id FROM users WHERE email = $1", email)
	_, _ = db.Exec("UPDATE users SET name = $1 WHERE id = $2", sql.Named("name", "ada")) // want "query takes 2 parameters, 1 given"
	args := []any{1, 2}
	_, _ = db.Query("SELECT id FROM users WHERE id = $1", args...)
	_, _ = db.Query("SELECT id FROM users WHERE " + email)      // want "\\[dynamic-query\\] query is not a constant string, so it is not checked"
	_, _ = db.Query(fmt.Sprintf("SELECT %s FROM users", email)) // want "\\[dynamic-query\\]"
	_, _ = db.Query(string(ByID), 1)
	byID := ByID
	_, _ = db.Query(string(byID), 1)
	_, _ = db.Prepare("SELECT oops FROM users") // want "\\[unknown-column\\]"
	_, _ = db.Exec("\xff")                      // want "\\[internal-error\\] .*invalid utf-8"
}

func Pgx(ctx context.Context, conn *pgx.Conn, pool *pgxpool.Pool, q string) {
	_, _ = conn.Exec(ctx, q)                                       // want "\\[dynamic-query\\]"
	_, _ = conn.Exec(ctx, "DELETE FROM users WHERE id = $1", 1, 2) // want "query takes 1 parameters, 2 given"
	_ = pool.QueryRow(ctx, "SELECT id FROM users WHERE id = $1", pgx.QueryExecModeSimpleProtocol, 1)
	var b pgx.Batch
	b.Queue("SELECT oops FROM users") // want "\\[unknown-column\\]"
	_, _ = conn.Exec(ctx, "INSERT INTO users (email) VALUES (@email)", pgx.NamedArgs{"email": "ada"})
	_, _ = conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", pgx.StrictNamedArgs{"email": "ada"})
}

type Text struct{ s string }

func (t *Text) Scan(v any) error { return nil }

type Node struct {
	ID     int64
	Parent *Node
}

type Pair struct {
	ID   int64
	Name *string
}

func (p *Pair) Scan(v any) error { return nil }

func Generic[T any](ctx context.Context, db *sqlx.DB, pool *pgxpool.Pool, dest *T, many *[]T) {
	_ = db.Select(dest, "SELECT id, email FROM users")
	_ = pgxscan.Select(ctx, pool, many, "SELECT id, email FROM users")
}

func Destinations(ctx context.Context, db *sqlx.DB, pool *pgxpool.Pool) {
	var null struct {
		Name any
		N2   []byte
		N3   sql.RawBytes
		N4   Text
	}
	_ = db.Get(&null, "SELECT name, name AS n2, name AS n3, name AS n4 FROM users")
	var node Node
	_ = db.Get(&node, `SELECT id, id AS "parent.id" FROM users`)
	_ = db.Get(&node, `SELECT id, id AS "parent.parent.id" FROM users`) // want "column `parent.parent.id` has no field"
	var pair Pair
	_ = pgxscan.Get(ctx, pool, &pair, "SELECT id, name FROM users")
	_ = pgxscan.Get(ctx, pool, &pair, "SELECT id, email FROM users") // want "column `email` has no field in plain\\.Pair, as scany"
	_ = pgxscan.Get(ctx, pool, &pair, "SELECT email FROM users")
}

func Sqlx(ctx context.Context, db *sqlx.DB, pool *pgxpool.Pool, q string) {
	var u User
	_ = pgxscan.Get(ctx, pool, &u, q) // want "\\[dynamic-query\\]"
	_ = db.Get(&u, "SELECT id, email FROM users WHERE id = $1", 1)
	_ = db.SelectContext(ctx, &u, "SELECT id FROM users WHERE id = $1")               // want "query takes 1 parameters, 0 given" "sqlx\\.Select scans rows into a slice, not plain\\.User"
	_, _ = db.NamedExec("INSERT INTO users (email, valu) VALUES (:email, :value)", u) // want "\\[unknown-column\\]" "`:value` is not in the fields of plain\\.User"
	_, _ = db.NamedExec("DELETE FROM users WHERE id = $1", u)                         // want "sqlx's Named functions bind :name placeholders, but the query numbers its parameters"
	_, _ = db.Exec("DELETE FROM users WHERE id = :id", 1)                             // want "the query has :name placeholders, which only sqlx's Named functions bind"
	_ = pgxscan.Get(ctx, pool, &u, "SELECT id, email FROM userz")                     // want "\\[unknown-table\\]"
}

type G0 struct {
	ID   int64
	Name string
	R1   *G1
	R2   *G2
	R3   *G3
	R4   *G4
	R5   *G5
	R6   *G6
	R7   *G7
	R8   *G8
}

type G1 struct {
	ID   int64
	Name string
	R0   *G0
	R2   *G2
	R3   *G3
	R4   *G4
	R5   *G5
	R6   *G6
	R7   *G7
	R8   *G8
}

type G2 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R3   *G3
	R4   *G4
	R5   *G5
	R6   *G6
	R7   *G7
	R8   *G8
}

type G3 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R4   *G4
	R5   *G5
	R6   *G6
	R7   *G7
	R8   *G8
}

type G4 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R3   *G3
	R5   *G5
	R6   *G6
	R7   *G7
	R8   *G8
}

type G5 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R3   *G3
	R4   *G4
	R6   *G6
	R7   *G7
	R8   *G8
}

type G6 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R3   *G3
	R4   *G4
	R5   *G5
	R7   *G7
	R8   *G8
}

type G7 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R3   *G3
	R4   *G4
	R5   *G5
	R6   *G6
	R8   *G8
}

type G8 struct {
	ID   int64
	Name string
	R0   *G0
	R1   *G1
	R2   *G2
	R3   *G3
	R4   *G4
	R5   *G5
	R6   *G6
	R7   *G7
}

type Loop []Loop

func Graph(db *sqlx.DB) {
	var g G0
	_ = db.Get(&g, `SELECT id, email AS name, id AS "r1.r2.id" FROM users`)
	_ = db.Get(&g, `SELECT id, email AS nope FROM users`)  // want "column `nope` has no field in plain\\.G0"
	_ = db.Get(&g, `SELECT id AS "r1.r2.nope" FROM users`) // want "column `r1.r2.nope` has no field in plain\\.G0"
	var loop struct{ ID Loop }
	_ = db.Get(&loop, `SELECT id FROM users`) // want "use int64 or int in Go"
}
