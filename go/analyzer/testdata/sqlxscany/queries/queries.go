package queries

import "github.com/jirikuncar/sqlty/go"

type User struct {
	ID    int64
	Email string
}

var GetUser = sqlty.SQL[User, func(id int64)](`SELECT id, email FROM users WHERE id = $1`) // want GetUser:"SELECT id, email FROM users"

var getUser = sqlty.SQL[User, sqlty.NoParams](`SELECT id, email FROM users`)

var _ = getUser
