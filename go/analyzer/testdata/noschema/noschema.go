package noschema

import "github.com/jirikuncar/sqlty/go"

type Row struct {
	Email string
}

var Get = sqlty.SQL[Row, sqlty.NoParams]("SELECT email FROM users") // want "sqlty: .*missing\\.sql"
