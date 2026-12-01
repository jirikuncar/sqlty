package cgo

// int one(void) { return 1; }
import "C"

import "github.com/jirikuncar/sqlty/go"

var One = C.one

var Missing = sqlty.SQL[sqlty.NoRows, sqlty.NoParams]("DELETE FROM users WHERE nope = 1") // want "\\[unknown-column\\]"
