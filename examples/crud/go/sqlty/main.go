package main

import (
	"context"
	"errors"
	"log"
	"time"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"
	"github.com/jirikuncar/sqlty/go"
	"github.com/jirikuncar/sqlty/go/pgxq"

	"github.com/jirikuncar/sqlty/examples/crud/go/serve"
)

type User struct {
	ID        int64     `json:"id"`
	Email     string    `json:"email"`
	Name      *string   `json:"name"`
	CreatedAt time.Time `json:"created_at" db:"created_at"`
}

var GetUser = sqlty.SQL[User, func(id int64)](`
	SELECT id, email, name, created_at FROM users WHERE id = $1`)

var AddUser = sqlty.SQL[User, func(email string, name *string)](`
	INSERT INTO users (email, name) VALUES ($1, $2) RETURNING id, email, name, created_at`)

func main() {
	db, err := pgxpool.New(context.Background(), serve.DSN())
	if err != nil {
		log.Fatal(err)
	}
	serve.Serve(
		func(ctx context.Context, id int64) (*User, error) {
			user, err := pgxq.One(ctx, db, GetUser, id)
			if errors.Is(err, pgx.ErrNoRows) {
				return nil, nil
			}
			return &user, err
		},
		func(ctx context.Context, body serve.NewUser) (*User, error) {
			user, err := pgxq.One(ctx, db, AddUser, body.Email, body.Name)
			return &user, err
		},
	)
}
