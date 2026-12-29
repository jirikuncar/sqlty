package foreignkeys

import "github.com/jirikuncar/sqlty/go"

type UserID int64

var UserOf = sqlty.SQL[UserID, func(id UserID)](`SELECT id FROM users WHERE id = $1`)

var AuthorOf = sqlty.SQL[UserID, func(id int64)](`SELECT user_id FROM posts WHERE id = $1`)

var Plain = sqlty.SQL[int64, sqlty.NoParams](`SELECT id FROM users`) // want "\\[column-type-mismatch\\] column `id` is foreignkeys\\.UserID in \\[types\\], but R is int64"
