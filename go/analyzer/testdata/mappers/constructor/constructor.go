package constructor

import (
	"strings"

	"github.com/jmoiron/sqlx"
	"github.com/jmoiron/sqlx/reflectx"

	"github.com/jirikuncar/sqlty/go"
)

type Tagged struct {
	UserID int64 `db:"id"`
}

var Delete = sqlty.SQL[sqlty.NoRows, func(id int64)](`DELETE FROM users WHERE id = :uid`)

func use(db *sqlx.DB) {
	db.Mapper = reflectx.NewMapperTagFunc("db", strings.ToLower, strings.ToUpper)
	var t Tagged
	_ = db.Get(&t, `SELECT id, email FROM users`)
	_, _ = db.NamedExec(string(Delete), t)
}
