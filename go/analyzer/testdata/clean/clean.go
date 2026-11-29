package clean

import (
	"context"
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

func Use(ctx context.Context, conn *pgx.Conn) {
	_, _ = pgxq.One(ctx, conn, GetUser, "ada@example.com")
	_, _ = pgxq.All(ctx, conn, ListUserPosts)
	_, _ = pgxq.Exec(ctx, conn, AddUser, "ada@example.com", nil)
}
