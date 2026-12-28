package jsontag

import (
	"strings"

	"github.com/jmoiron/sqlx"
	"github.com/jmoiron/sqlx/reflectx"
)

type Account struct {
	UserID int64 `json:"id,omitempty"`
	Email  string
}

type Swapped struct {
	Key string `json:"id" db:"key"`
	ID  int64  `json:"num" db:"id"`
}

func use(db, other *sqlx.DB) {
	db.Mapper = reflectx.NewMapperFunc("json", strings.ToLower)
	other.Mapper = reflectx.NewMapperFunc("json", strings.ToLower)
	var a Account
	_ = db.Get(&a, `SELECT id, email FROM users`)
	_ = db.Get(&a, `SELECT id AS userid, email FROM users`)
	var s Swapped
	_ = other.Get(&s, `SELECT id, email AS key FROM users`)
	_ = db.Get(&a, `SELECT id, name FROM users`) // want "column `name` has no field in jsontag\\.Account"
}
