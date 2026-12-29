package global

import (
	"github.com/georgysavva/scany/v2/dbscan"
	"github.com/jmoiron/sqlx"
)

type Account struct {
	UserID int64
	Email  string
}

func init() { sqlx.NameMapper = dbscan.SnakeCaseMapper }

func use(db *sqlx.DB) {
	var a Account
	_ = db.Get(&a, `SELECT id AS user_id, email FROM users`)
	_ = db.Get(&a, `SELECT id AS userid, email FROM users`) // want "column `userid` has no field in global\\.Account, as sqlx names fields \\(`field_name`\\)"
}
