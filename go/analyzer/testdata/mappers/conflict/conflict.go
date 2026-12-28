package conflict

import (
	"strings"

	"github.com/jmoiron/sqlx"
)

type Account struct{ UserID int64 }

type Tagged struct {
	UserID int64 `db:"id"`
}

func use(db *sqlx.DB) {
	sqlx.NameMapper = strings.ToUpper
	db.MapperFunc(strings.ToLower)
	var a Account
	_ = db.Get(&a, `SELECT id FROM users`)
	var t Tagged
	_ = db.Get(&t, `SELECT id, email FROM users`) // want "column `email` has no field in conflict\\.Tagged, as sqlx names fields \\(by tag\\)"
}
