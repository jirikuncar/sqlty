---
description: Type raw SQL in Go as a generic SQL[R, P] string and check each query against your schema in go vet or golangci-lint, with no generated code and no database.
---

# Go (go vet and golangci-lint)

!!! warning "Preview"
    The Go module builds from a checkout of the repository for now: it links the engine as
    a static library that `make go-lib` builds. Prebuilt libraries come with a release.

A query in Go is a string, and the struct you scan it into is a guess. pgx reports a
wrong guess when the query runs, here on the row of a user without posts:

```go
type UserPosts struct {
	Email string
	Title string
}

rows, _ := conn.Query(ctx, `
	SELECT u.email, p.title
	FROM users u LEFT JOIN posts p ON p.user_id = u.id`)
_, err := pgx.CollectRows(rows, pgx.RowToStructByName[UserPosts])
// can't scan into dest[1] (col: title): cannot scan NULL into *string
```

Code generators such as sqlc and pggen avoid the guess by writing the structs and the
functions for you. `sqlty.SQL[R, P]` keeps your own structs and your own SQL, and moves the
check to `go vet`, before the code runs.

## The pattern

`R` is the row struct, `P` a func type naming the parameters. Both exist only for the
compiler and the analyzer: at run time a `sqlty.SQL` is its string.

```go
package users

import (
	"time"

	"github.com/jirikuncar/sqlty/go"
)

type User struct {
	ID        int64
	Email     string
	Name      *string
	CreatedAt time.Time `db:"created_at"`
}

var GetUser = sqlty.SQL[User, func(email string)](`
	SELECT id, email, name, created_at FROM users WHERE email = $1`)

type UserPosts struct {
	Email string
	Title *string
	Posts int64
}

var ListUserPosts = sqlty.SQL[UserPosts, sqlty.NoParams](`
	SELECT u.email, p.title, COUNT(*) OVER (PARTITION BY u.id) AS posts
	FROM users u LEFT JOIN posts p ON p.user_id = u.id`)

var AddUser = sqlty.SQL[sqlty.NoRows, func(email string, name *string)](`
	INSERT INTO users (email, name) VALUES ($1, $2)`)
```

`pgxq` runs them with pgx v5, on a `pgx.Conn`, `pgxpool.Pool` or `pgx.Tx`:

```go
user, err := pgxq.One(ctx, conn, users.GetUser, "ada@example.com") // user is users.User
rows, err := pgxq.All(ctx, conn, users.ListUserPosts)               // rows is []users.UserPosts
_, err = pgxq.Exec(ctx, conn, users.AddUser, "bob@example.com", nil)
```

A query can also be a constant: `var GetUser sqlty.SQL[User, func(email string)] = "..."`.
`R` may be one value, such as `int64` for `SELECT count(*)`, which `pgxq` scans from the
only column.

The Go compiler checks what it can: `user` is a `User`, and a `sqlty.SQL` cannot be passed
where pgx takes a plain `string`. The analyzer checks the rest against the schema.

## Configure the schema

The analyzer reads the same configuration as `sqlty check`: the nearest `sqlty.toml`, or
`[tool.sqlty]` in a `pyproject.toml`, above each Go file.

`sqlty.toml`:

```toml
schema = "schema.sql"
```

`schema` takes `CREATE TABLE` files, directories and migrations, and `[rules]` sets the
severity of the rules, as for Python: see [Configuration](../reference/configuration.md).
A schema file that cannot be read is reported at the first query, as `sqlty: ...`.

## Run it in go vet

From a checkout of the repository, `make go-vet` builds the engine and `sqlty-vet`
(into `rust/target/go/`); then run it on your module:

```console
$ go vet -vettool=/path/to/sqlty/rust/target/go/sqlty-vet ./...
broken/broken.go:19:60: [unknown-column] column `emial` does not exist in `users`; did you mean `email`?
broken/broken.go:19:48: [column-type-mismatch] column `id` is BIGINT, but broken.User.ID is int32: use int64 or int
broken/broken.go:19:48: [column-name-mismatch] broken.User.Email matches no column of the query (looked for `email`)
broken/broken.go:19:48: [nullable-mismatch] column `nick` can be NULL, but broken.User.Nick is string: use *string
broken/broken.go:19:48: [column-name-mismatch] column `emial` has no field in broken.User
broken/broken.go:19:48: [param-type-mismatch] parameter $1 is BIGINT, but `id` in P is string: use int64 or int
broken/broken.go:66:38: [param-type-mismatch] argument `id` is int, but func(id string) expects string
```

Each finding is reported at the query, or at the `pgxq` call for its arguments. `[rules]`
sets the severity of every rule: `ignore` turns one off, and any other severity fails
`go vet`, which has no warnings. What it reports:

| Rule | When |
|------|------|
| [`unknown-table`](../reference/rules/unknown-table.md), [`unknown-column`](../reference/rules/unknown-column.md), ... | The SQL rules of `sqlty check`, with the severities of `[rules]` |
| [`column-name-mismatch`](../reference/rules/column-name-mismatch.md) | A column has no field of `R`, or a field matches no column. Fields match columns as `pgx.RowToStructByName` matches them: the `db` tag, else the name ignoring case and underscores, with the fields of embedded structs |
| [`column-type-mismatch`](../reference/rules/column-type-mismatch.md) | A field cannot hold every value of the column's type: an `int32` for a `BIGINT`. Types the table does not know, interfaces and `pgtype` types are accepted |
| [`nullable-mismatch`](../reference/rules/nullable-mismatch.md) | A column can be NULL, and its field is not a pointer, `sql.Null*` or `pgtype` type. |
| [`redundant-optional`](../reference/rules/redundant-optional.md) | A column is never NULL, and its field is a pointer (off by default) |
| [`column-count-mismatch`](../reference/rules/column-count-mismatch.md) | `R` is `sqlty.NoRows` for a query with rows, or a row type for one without, or one value such as `int64` for a query of several columns |
| [`param-count-mismatch`](../reference/rules/param-count-mismatch.md) | `P` takes another number of parameters than the query, or a `pgxq` call passes another number of arguments than `P` |
| [`param-type-mismatch`](../reference/rules/param-type-mismatch.md) | A parameter of `P` cannot hold the placeholder's type, or an argument of a `pgxq` call is not of `P`'s kind: an `int` passes for an `int64`, a `string` does not |
| [`dynamic-query`](../reference/rules/dynamic-query.md) | The query is not a constant string, so it is not checked (off by default) |

## Run it in golangci-lint

The analyzer is a golangci-lint [module plugin](https://golangci-lint.run/docs/plugins/module-plugins/).
`golangci-lint custom` builds a golangci-lint with it, from `.custom-gcl.yml`, with `path`
at the `go` directory of a checkout whose engine `make go-lib` built:

```yaml
version: v2.5.0
name: golangci-sqlty
plugins:
  - module: github.com/jirikuncar/sqlty/go
    import: github.com/jirikuncar/sqlty/go/golangci
    path: /path/to/sqlty/go
```

and `.golangci.yml` enables it:

```yaml
version: "2"
linters:
  default: none
  enable:
    - sqlty
  settings:
    custom:
      sqlty:
        type: module
        description: Checks sqlty.SQL[R, P] queries against the schema.
```

```console
golangci-lint custom            # builds ./golangci-sqlty
./golangci-sqlty run ./...
```

In VS Code, the Go extension runs that binary on save: set `"go.lintTool": "golangci-lint-v2"`
and point `"go.alternateTools": {"golangci-lint-v2": "/path/to/golangci-sqlty"}` at it. gopls
cannot load an analyzer of its own, so the findings come on save, not as you type.

## The example

[`go/example`](https://github.com/jirikuncar/sqlty/tree/main/go/example) holds the queries
above and a program that runs them. From a checkout:

```console
$ make go-vet          # build the engine and sqlty-vet, then go vet the example
$ make go-example      # the same, then build go/example/app
$ make go-lint         # golangci-lint with the plugin on the example
$ make go-test         # the analyzer's own tests
$ cd go/example && DATABASE_URL=postgres://localhost/app ./app
ada@example.com: Hello (1 posts)
bob@example.com: (none) (1 posts)
```

## How it compares

| | sqlc, pggen | sqlty |
|-|-------------|-------|
| You write | SQL in `.sql` files | SQL in Go, as `sqlty.SQL[R, P]` |
| Row and parameter types | Generated structs and functions | Your own structs, checked |
| Types come from | The schema files (sqlc) or a database (pggen) | The schema files; never a database |
| Checked | When you generate | In `go vet` and golangci-lint |

sqlc's `.sql` files can be checked by `sqlty check` too: see
[Queries in .sql files](../guide/sql-files.md).
