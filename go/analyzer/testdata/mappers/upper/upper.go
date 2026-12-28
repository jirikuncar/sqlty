package upper

import (
	"strings"

	"github.com/jmoiron/sqlx"

	"github.com/jirikuncar/sqlty/go"
)

type Account struct {
	UserID int64
	Email  string
}

var Rename = sqlty.SQL[sqlty.NoRows, func(name string, id int64)](`UPDATE users SET name = :name WHERE id = :ID`)

func use(db *sqlx.DB) {
	db.MapperFunc(strings.ToUpper)
	var a Account
	_ = db.Get(&a, `SELECT id AS "USERID", email AS "EMAIL" FROM users`)
	_ = db.Get(&a, `SELECT id AS "USERID", email FROM users`)
	_ = db.Get(&a, `SELECT id, email FROM users`) // want "column `id` has no field in upper\\.Account, as sqlx names fields \\(`FIELDNAME`\\)"
	_, _ = db.NamedExec(string(Rename), struct {
		ID   int64
		Name string
	}{})
	_, _ = db.NamedExec(string(Rename), Account{}) // want "`:name` is not in the fields of upper\\.Account, as sqlx names them \\(a `db` tag, else the uppercased name\\)" "`:ID` is not in the fields"
}
