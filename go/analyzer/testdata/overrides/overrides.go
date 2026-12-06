package overrides

import "github.com/jirikuncar/sqlty/go"

type UserID int64

type Token [16]byte

type User struct {
	ID    UserID
	Email string
}

var GetUser = sqlty.SQL[User, func(email string)](`SELECT id, email FROM users WHERE email = $1`)

var GetToken = sqlty.SQL[Token, func(token Token)](`SELECT token FROM kinds WHERE token = $1`)

type Alias = Token

var GetAlias = sqlty.SQL[Alias, sqlty.NoParams](`SELECT token FROM kinds`)

var GetOptional = sqlty.SQL[*Token, sqlty.NoParams](`SELECT token FROM kinds`)

type Plain struct {
	ID    int64
	Email string
}

var GetPlain = sqlty.SQL[Plain, sqlty.NoParams](`SELECT id, email FROM users`) // want "\\[column-type-mismatch\\] column `id` is overrides\\.UserID in \\[types\\], but overrides\\.Plain\\.ID is int64"

var ByString = sqlty.SQL[sqlty.NoRows, func(token string)](`DELETE FROM kinds WHERE token = $1`) // want "\\[param-type-mismatch\\] parameter \\$1 is overrides\\.Token in \\[types\\], but `token` in P is string"

var Flag = sqlty.SQL[int64, func(flag int)](`SELECT small FROM kinds WHERE flag = $1 LIMIT 1`)

var ByBool = sqlty.SQL[int64, func(flag bool)](`SELECT small FROM kinds WHERE flag = $1 LIMIT 1`) // want "\\[param-type-mismatch\\] parameter \\$1 is int in \\[types\\], but `flag` in P is bool"
