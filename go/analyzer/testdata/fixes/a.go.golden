package fixes

import "github.com/jirikuncar/sqlty/go"

type elsewhere struct {
	Name string
}

type split struct {
	Name string
}

var splitNames = sqlty.SQL[split, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but fixes\\.split\\.Name"
