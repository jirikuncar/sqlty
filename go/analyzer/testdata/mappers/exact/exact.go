package exact

import (
	"github.com/jmoiron/sqlx"
	"github.com/jmoiron/sqlx/reflectx"
)

type Account struct {
	ID    int64 `col:"id"`
	Email string
}

func use(db *sqlx.DB) {
	mapper := reflectx.NewMapper("col")
	db.Mapper = mapper
	var a Account
	_ = db.Get(&a, `SELECT id, email AS "Email" FROM users`)
	_ = db.Get(&a, `SELECT id, name AS "NAME" FROM users`) // want "column `NAME` has no field in exact\\.Account, as sqlx names fields \\(`FieldName`\\)"
}
