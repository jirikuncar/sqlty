package clean

import (
	"context"
	"database/sql"
	"time"

	"github.com/jackc/pgx/v5"

	"github.com/jirikuncar/sqlty/go"
	"github.com/jirikuncar/sqlty/go/pgxq"
)

type User struct {
	ID        int64
	Email     string
	Name      *string
	CreatedAt time.Time `db:"created_at"`
}

var GetUser = sqlty.SQL[User, func(email string)](`
	SELECT id, email, name, created_at FROM users WHERE email = $1`)

type UserPosts struct {
	Email string
	Title *string
	Posts int64
}

var ListUserPosts = sqlty.SQL[UserPosts, sqlty.NoParams](`
	SELECT u.email, p.title, COUNT(*) OVER (PARTITION BY u.id) AS posts
	FROM users u LEFT JOIN posts p ON p.user_id = u.id`)

var AddUser = sqlty.SQL[sqlty.NoRows, func(email string, name *string)](`
	INSERT INTO users (email, name) VALUES ($1, $2)`)

type UserID int64

type Base struct {
	ID UserID
}

// Scanned holds what pgx scans each column into besides the plain types.
type Scanned struct {
	Base
	Name      sql.NullString
	CreatedAt sql.NullTime `db:"created_at"`
	Email     any
	Mail      string `db:"email"`
}

var GetScanned = sqlty.SQL[Scanned, func(id any)](`
	SELECT id, name, created_at, email FROM users WHERE id = $1`)

var GetByID = sqlty.SQL[Base, func(id int64)]("SELECT id FROM users WHERE id = $1")

const someID = 7

func Use(ctx context.Context, conn *pgx.Conn) {
	_, _ = pgxq.One(ctx, conn, GetUser, "ada@example.com")
	_, _ = pgxq.All(ctx, conn, ListUserPosts)
	_, _ = pgxq.Exec(ctx, conn, AddUser, "ada@example.com", nil)
	_, _ = pgxq.One(ctx, conn, GetScanned, 1)
	_, _ = pgxq.One(ctx, conn, GetByID, 42)
	_, _ = pgxq.One(ctx, conn, GetByID, -(someID + 1))
}
