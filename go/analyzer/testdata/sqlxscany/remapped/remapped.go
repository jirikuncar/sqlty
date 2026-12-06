package remapped

import (
	"github.com/jmoiron/sqlx"

	"github.com/jirikuncar/sqlty/go"
)

type short struct {
	ID int64
}

var getUser = sqlty.SQL[short, sqlty.NoParams](`SELECT id FROM users`)

func get(db *sqlx.DB) {
	var s struct{ Other int64 }
	_ = db.Unsafe().Get(&s, string(getUser))
}
