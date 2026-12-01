package main

import (
	"context"
	"errors"
	"log"

	"github.com/jackc/pgx/v5"
	"github.com/jackc/pgx/v5/pgxpool"

	"github.com/jirikuncar/sqlty/examples/crud/go/serve"
	"github.com/jirikuncar/sqlty/examples/crud/go/sqlc/db"
)

func main() {
	pool, err := pgxpool.New(context.Background(), serve.DSN())
	if err != nil {
		log.Fatal(err)
	}
	queries := db.New(pool)
	serve.Serve(
		func(ctx context.Context, id int64) (*db.User, error) {
			user, err := queries.GetUser(ctx, id)
			if errors.Is(err, pgx.ErrNoRows) {
				return nil, nil
			}
			return &user, err
		},
		func(ctx context.Context, body serve.NewUser) (*db.User, error) {
			user, err := queries.AddUser(ctx, db.AddUserParams{Email: body.Email, Name: body.Name})
			return &user, err
		},
	)
}
