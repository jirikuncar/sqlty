package unknown

import (
	"database/sql"

	"github.com/jmoiron/sqlx"

	"github.com/jirikuncar/sqlty/go"
)

type Account struct {
	UserID int64 `db:"id"`
	Email  string
}

type Tagged struct {
	Base
	UserID int64          `db:"id"`
	Name   sql.NullString `db:"name"`
	Note   string         `db:"-"`
}

type Base struct {
	Email string `db:"email"`
}

var Rename = sqlty.SQL[sqlty.NoRows, func(name string, id int64)](`UPDATE users SET name = :name WHERE id = :uid`)

func use(db *sqlx.DB, custom func(string) string) {
	db.MapperFunc(custom)
	var a Account
	_ = db.Get(&a, `SELECT id, name FROM users`)
	var t Tagged
	_ = db.Get(&t, `SELECT id, email, name FROM users`)
	_ = db.Get(&t, `SELECT u.id, u.email, u.name FROM users u`)
	_ = db.Get(&t, `SELECT id, created_at FROM users`) // want "column `created_at` has no field in unknown\\.Tagged, as sqlx names fields \\(by tag\\)"
	_, _ = db.NamedExec(string(Rename), a)
	_, _ = db.NamedExec(string(Rename), t) // want "`:uid` is not in the fields of unknown\\.Tagged, as sqlx names them \\(a `db` tag, else what its mapper returns\\)" "`:name` is sql\\.NullString"
}
