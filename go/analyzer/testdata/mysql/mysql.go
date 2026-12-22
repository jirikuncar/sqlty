package mysql

import (
	"context"
	"database/sql"
	"encoding/json"
	"time"

	"github.com/jirikuncar/sqlty/go"
)

type User struct {
	ID        int64
	Email     string
	Name      sql.NullString
	Active    bool
	Visits    uint32
	Score     string
	CreatedAt time.Time
	Born      *int16
	Kind      string
	Flags     []byte
	Doc       json.RawMessage
}

var GetUser = sqlty.SQL[User, func(email string, active bool)](`
	SELECT id, email, name, active, visits, score, created_at, born, kind, flags, doc
	FROM users WHERE email = ? AND active = ?`)

type Wrong struct {
	ID     int32
	Name   string
	Visits int32
	Score  float32
}

var GetWrong = sqlty.SQL[Wrong, func(id string)](`SELECT id, name, visits, score FROM users WHERE id = ?`) // want "\\[column-type-mismatch\\] column `id` is BIGINT in MySQL, but mysql\\.Wrong\\.ID is int32: use int64 or int in Go" "\\[nullable-mismatch\\] column `name` can be NULL, but mysql\\.Wrong\\.Name is string: use \\*string" "column `visits` is UINT in MySQL, but mysql\\.Wrong\\.Visits is int32: use uint32 or uint64 or uint or int64 or int in Go" "column `score` is DECIMAL\\(10, 2\\) in MySQL, but mysql\\.Wrong\\.Score is float32: use string or \\[\\]byte or float64 in Go" "\\[param-type-mismatch\\] parameter 1 is BIGINT in MySQL, but `id` in P is string: use int64 or int in Go"

var TooMany = sqlty.SQL[sqlty.NoRows, func(id int64)](`DELETE FROM users WHERE id = ? AND email = ?`) // want "\\[param-count-mismatch\\] query takes 2 parameters, but P func\\(id int64\\) has 1"

func Use(ctx context.Context, db *sql.DB) {
	_, _ = db.QueryContext(ctx, string(GetUser), "ada@example.com", 1)                               // want "argument `active` is int, but func\\(email string, active bool\\) expects bool"
	_, _ = db.QueryContext(ctx, string(GetUser), sql.Named("email", "a"), sql.Named("active", true)) // want "\\[param-count-mismatch\\] go-sql-driver/mysql rejects sql\\.Named arguments"
	_, _ = db.ExecContext(ctx, "DELETE FROM users WHERE id = ?", sql.Named("id", 1))                 // want "go-sql-driver/mysql rejects sql\\.Named arguments"
}
