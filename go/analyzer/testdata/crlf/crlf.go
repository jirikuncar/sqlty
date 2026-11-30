package crlf

import "github.com/jirikuncar/sqlty/go"

type Row struct {
	Email string
	Emial string
}

var Get = sqlty.SQL[Row, sqlty.NoParams](`SELECT email,

emial FROM users`) // want "\\[unknown-column\\]"
