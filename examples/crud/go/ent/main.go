package main

import (
	"context"
	"database/sql"
	"log"

	entsql "entgo.io/ent/dialect/sql"
	_ "github.com/jackc/pgx/v5/stdlib"

	"github.com/jirikuncar/sqlty/examples/crud/go/ent/db"
	"github.com/jirikuncar/sqlty/examples/crud/go/serve"
)

func main() {
	conn, err := sql.Open("pgx", serve.DSN())
	if err != nil {
		log.Fatal(err)
	}
	client := db.NewClient(db.Driver(entsql.OpenDB("postgres", conn)))
	serve.Serve(
		func(ctx context.Context, id int64) (*db.User, error) {
			user, err := client.User.Get(ctx, id)
			if db.IsNotFound(err) {
				return nil, nil
			}
			return user, err
		},
		func(ctx context.Context, body serve.NewUser) (*db.User, error) {
			return client.User.Create().SetEmail(body.Email).SetNillableName(body.Name).Save(ctx)
		},
	)
}
