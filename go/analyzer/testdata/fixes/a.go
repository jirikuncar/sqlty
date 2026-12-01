package fixes

import "github.com/jirikuncar/sqlty/go"

var Contacts = sqlty.SQL[Contact, sqlty.NoParams](`SELECT name, email FROM users`) // want "\\[nullable-mismatch\\]" "\\[redundant-optional\\]"

var Again = sqlty.SQL[Contact, sqlty.NoParams]("SELECT name, email FROM users") // want "\\[nullable-mismatch\\]" "\\[redundant-optional\\]"

var Pair = sqlty.SQL[Pairs, sqlty.NoParams](`SELECT name, name AS nick FROM users`) // want "Pairs\\.Name is string" "Pairs\\.Nick is string"

var Scalar = sqlty.SQL[string, sqlty.NoParams](`SELECT name FROM users`) // want "\\[nullable-mismatch\\] column `name` can be NULL, but R is string"

var Raw = sqlty.SQL[string, sqlty.NoParams](`SELECT emial FROM users`) // want "\\[unknown-column\\] column `emial`"

var Quoted = sqlty.SQL[string, sqlty.NoParams]("SELECT emial FROM userz") // want "\\[unknown-table\\] table `userz`"

var Escaped = sqlty.SQL[string, sqlty.NoParams]("SELECT emial FROM users\t") // want "\\[unknown-column\\] column `emial`"
