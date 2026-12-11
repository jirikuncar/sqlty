package noschema

import (
	"database/sql"

	"github.com/jirikuncar/sqlty/go"
)

type Row struct {
	Email string
}

var Get = sqlty.SQL[Row, sqlty.NoParams]("SELECT email FROM users") // want "sqlty: .*missing\\.sql"

func Plain(db *sql.DB, where string) {
	_, _ = db.Query("SELECT oops FROM userz WHERE id = $1")
	_, _ = db.Query("SELECT id FROM users WHERE " + where)
}
