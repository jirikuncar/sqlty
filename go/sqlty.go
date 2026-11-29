// Package sqlty types raw SQL for the Go compiler and the sqlty analyzer.
//
// SQL[R, P] is a query string whose rows are R and whose parameters are the arguments of
// the func type P. Neither exists at run time: a SQL value is its string, and converting it
// costs nothing.
//
//	var GetUser = sqlty.SQL[User, func(email string)](
//		`SELECT id, email, name FROM users WHERE email = $1`)
//
//	user, err := pgxq.One(ctx, conn, GetUser, "ada@example.com") // user is User
//
// go vet -vettool=$(which sqlty-vet) compares each query with R and P against the schema
// that sqlty.toml names.
package sqlty

// SQL is a query returning rows of R, run with the arguments of P, a func type.
type SQL[R, P any] string

// NoParams is the P of a query without parameters.
type NoParams = func()

// NoRows is the R of a statement that returns no rows.
type NoRows struct{}
