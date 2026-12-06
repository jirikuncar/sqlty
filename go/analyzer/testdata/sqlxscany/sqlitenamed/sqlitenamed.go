package sqlitenamed

import (
	"github.com/jmoiron/sqlx"

	"github.com/jirikuncar/sqlty/go"
)

type user struct {
	ID    int64
	Email string
}

var byID = sqlty.SQL[user, func(id int64)](`SELECT id, email FROM users WHERE id = :id`)

func get(db *sqlx.DB) {
	var u user
	_ = db.Get(&u, string(byID), 1)
}
