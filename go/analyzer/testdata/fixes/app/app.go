package main

import "github.com/jirikuncar/sqlty/go"

type Contact struct {
	Name string
}

var Contacts = sqlty.SQL[Contact, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\]"

func main() {}

var Typo = sqlty.SQL[string, sqlty.NoParams](`SELECT emial FROM users`) // want "\\[unknown-column\\]"
