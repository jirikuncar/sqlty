// Command app creates the schema in DATABASE_URL and runs the queries of package users.
package main

import (
	"context"
	"fmt"
	"log"
	"os"

	"github.com/jackc/pgx/v5"

	"github.com/jirikuncar/sqlty/go/example/users"
	"github.com/jirikuncar/sqlty/go/pgxq"
)

func main() {
	ctx := context.Background()
	conn, err := pgx.Connect(ctx, os.Getenv("DATABASE_URL"))
	if err != nil {
		log.Fatal(err)
	}
	defer conn.Close(ctx)
	if err := run(ctx, conn); err != nil {
		log.Fatal(err)
	}
}

func run(ctx context.Context, conn *pgx.Conn) error {
	schema, err := os.ReadFile("schema.sql")
	if err != nil {
		return err
	}
	if _, err := conn.Exec(ctx, string(schema)); err != nil {
		return err
	}
	ada := "Ada"
	if _, err := pgxq.Exec(ctx, conn, users.AddUser, "ada@example.com", &ada); err != nil {
		return err
	}
	if _, err := pgxq.Exec(ctx, conn, users.AddUser, "bob@example.com", nil); err != nil {
		return err
	}
	user, err := pgxq.One(ctx, conn, users.GetUser, "ada@example.com")
	if err != nil {
		return err
	}
	if _, err := pgxq.Exec(ctx, conn, users.AddPost, user.ID, "Hello"); err != nil {
		return err
	}
	rows, err := pgxq.All(ctx, conn, users.ListUserPosts)
	if err != nil {
		return err
	}
	for _, row := range rows {
		title := "(none)"
		if row.Title != nil {
			title = *row.Title
		}
		fmt.Printf("%s: %s (%d posts)\n", row.Email, title, row.Posts)
	}
	return nil
}
