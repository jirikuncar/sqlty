package sqlite

import (
	"context"
	"database/sql"
	"time"

	"github.com/jirikuncar/sqlty/go"
)

type User struct {
	ID        int64
	Email     string
	Name      *string
	Active    bool
	Score     float64
	Price     float64
	CreatedAt time.Time
	Avatar    *[]byte
}

var GetUser = sqlty.SQL[User, func(id int64)](`
	SELECT id, email, name, active, score, price, created_at, avatar FROM users WHERE id = ?1`)

type Wrong struct {
	ID     int32
	Active int64
	Score  float32
}

var GetWrong = sqlty.SQL[Wrong, func(active int64)](`SELECT id, active, score FROM users WHERE active = ?`) // want "column `id` is INT in SQLite, but sqlite\\.Wrong\\.ID is int32: use int64 or int in Go" "column `active` is BOOLEAN in SQLite, but sqlite\\.Wrong\\.Active is int64: use bool in Go" "column `score` is FLOAT in SQLite, but sqlite\\.Wrong\\.Score is float32: use float64 in Go" "\\[param-type-mismatch\\] parameter 1 is BOOLEAN in SQLite, but `active` in P is int64: use bool in Go"

func Use(ctx context.Context, db *sql.DB) {
	stmt, _ := db.PrepareContext(ctx, string(GetUser))
	_ = stmt.QueryRowContext(ctx, "1") // want "argument `id` is string, but func\\(id int64\\) expects int64"
}
