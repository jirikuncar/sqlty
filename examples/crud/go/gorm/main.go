package main

import (
	"context"
	"errors"
	"log"
	"time"

	"gorm.io/driver/postgres"
	"gorm.io/gorm"
	"gorm.io/gorm/logger"

	"github.com/jirikuncar/sqlty/examples/crud/go/serve"
)

type User struct {
	ID        int64     `json:"id"`
	Email     string    `json:"email"`
	Name      *string   `json:"name"`
	CreatedAt time.Time `json:"created_at" gorm:"default:now()"`
}

func main() {
	db, err := gorm.Open(postgres.Open(serve.DSN()), &gorm.Config{Logger: logger.Discard})
	if err != nil {
		log.Fatal(err)
	}
	serve.Serve(
		func(ctx context.Context, id int64) (*User, error) {
			user, err := gorm.G[User](db).Where("id = ?", id).First(ctx)
			if errors.Is(err, gorm.ErrRecordNotFound) {
				return nil, nil
			}
			return &user, err
		},
		func(ctx context.Context, body serve.NewUser) (*User, error) {
			user := User{Email: body.Email, Name: body.Name}
			return &user, gorm.G[User](db).Create(ctx, &user)
		},
	)
}
