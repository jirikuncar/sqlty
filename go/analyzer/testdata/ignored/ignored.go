package ignored

import "github.com/jirikuncar/sqlty/go"

type Row struct {
	Name string
}

var Get = sqlty.SQL[Row, sqlty.NoParams]("SELECT email FROM users")
