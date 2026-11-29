// Package users holds the queries of the example, typed with sqlty.SQL.
package users

import (
	"time"

	"github.com/jirikuncar/sqlty/go"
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
	FROM users u LEFT JOIN posts p ON p.user_id = u.id
	ORDER BY u.email, p.title`)

var AddUser = sqlty.SQL[sqlty.NoRows, func(email string, name *string)](`
	INSERT INTO users (email, name) VALUES ($1, $2)`)

var AddPost = sqlty.SQL[sqlty.NoRows, func(userID int64, title string)](`
	INSERT INTO posts (user_id, title) VALUES ($1, $2)`)
