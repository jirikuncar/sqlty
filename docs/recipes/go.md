---
description: Type raw SQL in Go as a generic SQL[R, P] string and check each query against your schema in go vet or golangci-lint, with no generated code and no database.
---

# Go (go vet and golangci-lint)

!!! warning "Preview"
    `go get github.com/jirikuncar/sqlty/go` gives `sqlty.SQL` and `pgxq`, which need no
    engine. The analyzer links the engine: `sqlty-vet` comes prebuilt for macOS and
    Linux with glibc 2.35 or newer (not Alpine), and the golangci-lint plugin builds
    from a checkout.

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

`sqlty.SQL[R, P]` keeps your own structs and your own SQL, generates no code, and moves
the check to `go vet`, before the code runs. Try it in the [playground](../playground.md):
its "Go (go vet)" example runs the analyzer in your browser.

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
`R` may be one value, which `pgxq` scans from the only column: `int64` for
`SELECT count(*)`, `time.Time`, or a `sql.Scanner` such as `pgtype.Numeric`.

`pgxq.Each` yields the rows one at a time, and `QueueAll`, `QueueOne` and `QueueExec` add
a query to a `pgx.Batch`, scanning its rows when the batch's results are read:

```go
for post, err := range pgxq.Each(ctx, conn, users.ListUserPosts) {
	// post is a users.UserPosts
}

var b pgx.Batch
var posts []users.UserPosts
pgxq.QueueAll(&b, &posts, users.ListUserPosts)
err = conn.SendBatch(ctx, &b).Close()
```

pgx can run the query itself, as `string(q)`: the analyzer checks the arguments of
`conn.Query(ctx, string(users.GetUser), email)`, `QueryRow`, `Exec` and `Batch.Queue` too.

A helper of your own is checked like `pgxq` when its last parameters are a `sqlty.SQL[R, P]`
and a variadic `...any`:

```go
func run[R, P any](db *sql.DB, q sqlty.SQL[R, P], args ...any) { db.Exec(string(q), args...) }

run(db, users.AddUser, "bob@example.com") // param-count-mismatch: takes 2 arguments, 1 given
```

A query passed as a plain constant string is checked too, once a schema is set: a literal,
a named constant or a constant concatenation given to `database/sql`, pgx, sqlx or scany. Its
SQL is checked against the schema, and its placeholders against the call's arguments, with no
row or parameter types to compare. A project with a schema may see new findings in such
calls. A query built at run time is not checked: `dynamic-query` reports it.

```go
db.Query("SELECT id FROM users WHERE id = $1")          // param-count-mismatch: query takes 1 parameters, 0 given
db.NamedExec("INSERT INTO users (email, valu) VALUES (:email, :value)", u) // unknown-column
```

### Named arguments

pgx's `NamedArgs`, `StrictNamedArgs`, `StructArgs` and `StrictStructArgs` bind `@name`
placeholders. The analyzer checks each placeholder has a value: pgx binds NULL for a
missing `NamedArgs` key, so write `nil` to mean NULL. A `Strict` form also may not name
anything the query does not use, and a struct gives its exported fields, named by their
`db` tag or else the field name. With `sqlty.SQL[R, P]`, each value must fit its parameter of
`P`, and the query names its parameters `@name` once `P` declares them and it numbers none:

```go
var Rename = sqlty.SQL[sqlty.NoRows, func(name string, email string)](
	"UPDATE users SET name = @name WHERE email = @email")

conn.Exec(ctx, string(Rename), pgx.NamedArgs{"name": "Ada", "emial": "ada@example.com"})
// param-count-mismatch: `@email` has no value in pgx.NamedArgs (pgx binds NULL)
conn.Exec(ctx, string(Rename), pgx.NamedArgs{"name": "Ada", "email": 1})
// param-type-mismatch: `email` is int, but func(name string, email string) expects string
conn.Exec(ctx, string(Rename), "Ada", "ada@example.com")
// param-count-mismatch: the query has @name placeholders, which only pgx's NamedArgs bind
```

`database/sql`'s `sql.Named` values are checked as the driver binds them: by name on SQLite
(`:name`, `@name`, `$name`), by position on PostgreSQL, whose drivers drop the names, and
reported on MySQL, whose driver rejects them.

A helper that takes the query as a plain `string` is checked once `[[functions]]` names it
by its package path, with a method's type:

`sqlty.toml`:

```toml
[[functions]]
import-path = "example.com/app/db.Store.Run"
query-param = "query"
```

```go
func (s *Store) Run(query string, args ...any) { s.db.Exec(query, args...) }

s.Run("DELETE FROM fooo WHERE id = $1", 1) // unknown-table
```

The Go compiler checks what it can: `user` is a `User`, and a `sqlty.SQL` cannot be passed
where pgx takes a plain `string`. The analyzer checks the rest against the schema.

Fields and parameters take the Go types pgx scans and encodes: an enum column a `string`
or a type of string kind, `INTERVAL` a `time.Duration`, `INET` a `netip.Prefix`, and so
on. A type of your own is accepted for any column when it is a `sql.Scanner`, and for any
parameter when it is a `driver.Valuer`, as every `pgtype` type is.

### Composite types

A column of a composite type (`CREATE TYPE address AS (street text, zip int)`) scans into a
struct once pgx knows the type, which it learns from the database:

```go
t, err := conn.LoadType(ctx, "address")
if err != nil {
	return err
}
conn.TypeMap().RegisterType(t)
```

pgx fills the exported fields of the struct in the order of the type's fields, not by name, so
the analyzer compares them in that order: their number, and each field as a column.
A composite field can be NULL, unless its type is a domain with `NOT NULL`, so such a field is a
pointer or another nullable type:

```go
type Address struct {
	Street *string
	Zip    *int32
}
```

An array of a composite type scans into a slice of the struct, and an unregistered type
into a `string` or `[]byte`, as its text `(Main,11000)`.

## Run it with `database/sql`

`database/sql` runs the query as `string(q)` too, on PostgreSQL, MySQL or SQLite. The
analyzer checks the arguments of `Query`, `QueryRow` and `Exec`, and of their `Context`
forms, on a `*sql.DB`, `*sql.Tx` or `*sql.Conn`, and on a local `*sql.Stmt` variable that
`Prepare` or `PrepareContext` assigned from a query:

```go
rows, err := db.QueryContext(ctx, string(users.GetUser), "ada@example.com")

stmt, err := db.PrepareContext(ctx, string(users.AddUser))
_, err = stmt.ExecContext(ctx, "bob@example.com", nil)
```

A statement held in a field or a package variable is not checked, nor is a local one that
is assigned another query or has its address taken, nor are the arguments of a call that
passes a `sql.Out`. `R` is checked against the query, but not against the
`Scan` that reads its rows: `database/sql` scans columns by position into the arguments of
`Scan`.

## Run it with sqlx or scany

[sqlx](https://github.com/jmoiron/sqlx) and [scany](https://github.com/georgysavva/scany)
scan rows into your structs. The analyzer checks their calls given `string(q)`: the
arguments of sqlx's `Get`, `Select`, `Queryx`, `QueryRowx` and `MustExec` (and their
`Context` forms), and of scany's `pgxscan` and `sqlscan` `Get` and `Select`, and the
destination of each `Get` and `Select`:

```go
var posts []users.UserPosts
err := sqlx.SelectContext(ctx, db, &posts, string(users.ListUserPosts))
var user users.User
err = pgxscan.Get(ctx, pool, &user, string(users.GetUser), "ada@example.com")
```

`Get` takes a pointer to one row, `Select` a pointer to a slice of rows or of row
pointers; a row is `R`, another struct, or one value, and scany also scans a
`map[string]T`. Each column must have a field, named as the library names it: a `db` tag,
else the lowercased field name in sqlx (`CreatedAt` is `createdat`) and the snake-case name
in scany (`created_at`), with the fields of embedded structs, and those of a nested or
tagged embedded struct prefixed with its name and a `.`. A row other than `R` is also
checked for the column types and nullability; `R` is checked at the query, also when another
package declares it.

sqlx's `NamedExec` and `NamedQuery` take `:name` placeholders, and the other calls numbered
ones. Name the parameters of `P` in the order the placeholders first appear, and pass a
struct, a pointer to one, a slice of them, or a map literal with constant keys: each `:name`
must be a field (a `db` tag, else the lowercased name) or a key of the map, of the type `P`
gives it. sqlx reads `::` as an escaped `:`, so a named query casts with `CAST(x AS type)`.

```go
var Rename = sqlty.SQL[sqlty.NoRows, func(name *string, id int64)](`
	UPDATE users SET name = :name WHERE id = :id`)

_, err = db.NamedExec(string(Rename), map[string]any{"name": nil, "id": 1})
```

A map built at run time is not checked. The destination of a constant query is checked as
that of a `string(q)`, only without `redundant-optional`. Its fields need the types a
`SQL[R, P]` accepts, which are stricter than what `database/sql` converts: a `BIGINT` into an `int32`, which fails
on large values, and a `TIMESTAMPTZ` into a `string`, which does not fail, are both
`column-type-mismatch`:

```go
var row struct{ ID int32 }
err = db.Get(&row, `SELECT id, email FROM users WHERE id = $1`, 1) // `id` is BIGINT, no field for `email`
```

### Prepared statements

The calls of a local variable that holds what `Preparex` or `PrepareNamed` returns, or
`tx.Stmtx` or `tx.NamedStmt` of it, are checked as the calls of the same name given the query:

```go
stmt, err := db.Preparex(string(users.GetUser))
err = stmt.Get(&user, 1) // argument `email` is int
```

### `IN` lists

The query of `sqlx.In` is checked where it is written, each slice argument at an `IN (?)`, and
the query it returns, or `Rebind` of it, where it scans rows:

```go
q, args, err := sqlx.In(`SELECT id, email FROM users WHERE id IN (?)`, ids)
err = db.Select(&found, db.Rebind(q), args...)
```

### Field names

The analyzer reads the names a package gives sqlx with `NameMapper`, `MapperFunc`, or a `Mapper`
that `reflectx.NewMapper` or `NewMapperFunc` makes, and those a scany `API` is built with by
`dbscan.WithFieldNameMapper` and `WithStructTagKey`, when the function is `strings.ToLower`,
`strings.ToUpper` or `dbscan.SnakeCaseMapper`. With another function, only structs whose every
field has a tag are checked, and with other options, or sqlx's `Unsafe`, none are. A mapper set
in another package is not seen.

## MySQL and SQLite

For MySQL or SQLite, set the dialect and write `?` placeholders:

`sqlty.toml`:

```toml
dialect = "mysql"
schema = "schema.sql"
```

```go
var GetUser = sqlty.SQL[User, func(email string)](`
	SELECT id, email, name, created_at FROM users WHERE email = ?`)
```

A nullable column takes a pointer or a `sql.Null*` type, such as `sql.NullString`. Other
fields take the types the drivers scan, which differ by dialect:

| Column | PostgreSQL (pgx) | MySQL ([go-sql-driver/mysql](https://github.com/go-sql-driver/mysql)) | SQLite ([mattn/go-sqlite3](https://github.com/mattn/go-sqlite3), [modernc.org/sqlite](https://pkg.go.dev/modernc.org/sqlite)) |
|---|---|---|---|
| `BIGINT` | `int64`, `int` | `int64`, `int` | `int64`, `int`, as every integer type |
| `INT` | `int32` or wider | `int32` or wider; `INT UNSIGNED` `uint32` or wider, `int64` | `int64`, `int` |
| `BOOLEAN` | `bool` | `bool` or an integer, as `TINYINT(1)` | `bool`; a parameter also `int64`, `int` |
| `DECIMAL` | `pgtype.Numeric`, `float64`, `string` | `string`, `[]byte`, `float64` | `float64`, `string` |
| `TEXT`, `VARCHAR`, `ENUM` | `string`, `[]byte` | `string`, `[]byte` | `string`, `[]byte` |
| `BLOB`, `BYTEA` | `[]byte` | `[]byte`, `string` | `[]byte`, `string` |
| `DATETIME`, `TIMESTAMP`, `DATE` | `time.Time` | `time.Time` with `parseTime=true`, `string`, `[]byte` | `time.Time`, `string` |
| `JSON` | any type, as pgx decodes JSON | `[]byte`, `string` | `string`, `[]byte` |

Other dialects take the PostgreSQL column, where an unsigned integer such as DuckDB's
`UTINYINT` scans into its unsigned type or wider, or a wider signed one; and `[types]` overrides an entry of any dialect.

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

`[types]` names the Go type of a SQL type or a column, written as its import path and
name, or as a built-in type:

`sqlty.toml`:

```toml
[types]
UUID = "github.com/google/uuid.UUID"
"users.id" = "example.com/app/users.UserID"
NUMERIC = "float64"
```

A field or parameter must then have that type, its pointer for a nullable column, or a
type whose underlying type it names; `BOOLEAN = "int"` accepts a `type Flag int`. A
`table.column` key types that column wherever a query reads it, and a parameter takes the
entry of its SQL type.

## Run it in go vet

`brew install jirikuncar/sqlty/sqlty-vet` installs `sqlty-vet` on its own, without
`sqlty`. From a checkout of the repository, `make go-vet` builds it into
`rust/target/go/`. Then run it on your module:

```console
$ go vet -vettool=$(which sqlty-vet) ./...
broken/broken.go:19:60: [unknown-column] column `emial` does not exist in `users`; did you mean `email`?
broken/broken.go:19:48: [column-type-mismatch] column `id` is BIGINT in PostgreSQL, but broken.User.ID is int32: use int64 or int in Go
broken/broken.go:19:48: [column-name-mismatch] broken.User.Email matches no column of the query (looked for `email`)
broken/broken.go:19:48: [nullable-mismatch] column `nick` can be NULL, but broken.User.Nick is string: use *string
broken/broken.go:19:48: [column-name-mismatch] column `emial` has no field in broken.User
broken/broken.go:19:48: [param-type-mismatch] parameter $1 is BIGINT in PostgreSQL, but `id` in P is string: use int64 or int in Go
broken/broken.go:66:38: [param-type-mismatch] argument `id` is int, but func(id string) expects string
```

With Go 1.26 or newer, `-fix` applies what it can fix: a field of a column that can be NULL
becomes a pointer (`nullable-mismatch`), a pointer of a column that is never NULL its value
(`redundant-optional`), and a misspelled table or column the name it suggests.

A field changes type only where nothing else reads it: its struct is declared in the
query's file, the package names the struct only as the row type of `sqlty.SQL` and never
reads the field, every query scans it from columns of one nullability, and no exported
name reaches the struct, such as an exported query variable (unless the package is
`main`). The analyzer sees only the files of the current build, so a file behind other
build tags, or a test when golangci-lint runs with `run.tests: false`, may still read the
field; so may a conversion of the row to an unnamed struct. `go build` reports each. A name in the SQL is fixed when the query is one string literal without
escapes. A fix can uncover another, such as a misspelled column of a misspelled table,
which the next run fixes. `-diff` prints the patch instead of applying it (paths shortened):

```console
$ go vet -vettool=$(which sqlty-vet) -fix -diff ./...
--- contacts/contacts.go (old)
+++ contacts/contacts.go (new)
@@ -3,7 +3,7 @@
 import "github.com/jirikuncar/sqlty/go"

 type contact struct {
-	Name  string
+	Name  *string
 	Email string
 }

```

`golangci-lint run --fix` and the playground's "Fix All in File" apply the same fixes.

In GitHub Actions, the action in the repository's `go` directory downloads the `sqlty-vet`
of its release (the GitHub Release `go/vX.Y.Z`), checks it against the digest GitHub
records for the asset, and runs it under `go vet`. Each finding fails the job and stays in
the log; GitHub annotates the first ones on their lines:

```yaml
- uses: actions/setup-go@v7
  with:
    go-version-file: go.mod
- uses: jirikuncar/sqlty/go@v0.10.0
  # with:
  #   working-directory: .  # the directory of go.mod
  #   args: ./...           # the flags and packages of go vet
```

The release follows the action's commit, so pinning the action to a commit SHA pins
`sqlty-vet` too; `version` picks another. With `install-only: true` it only installs
`sqlty-vet` and puts it on `PATH`, for a `go vet` of your own, such as one per module:

```yaml
- uses: jirikuncar/sqlty/go@v0.10.0
  id: sqlty
  with:
    install-only: true
- run: for m in api worker; do (cd "$m" && go vet -vettool="$VETTOOL" ./...); done
  env:
    VETTOOL: ${{ steps.sqlty.outputs.path }}
```

It runs on Linux and macOS runners.

Each finding is reported at the query, or at the call for its arguments. `[rules]`
sets the severity of every rule: `ignore` turns one off, and any other severity fails
`go vet`, which has no warnings. What it reports:

| Rule | When |
|------|------|
| [`unknown-table`](../reference/rules/unknown-table.md), [`unknown-column`](../reference/rules/unknown-column.md), ... | The SQL rules of `sqlty check`, with the severities of `[rules]` |
| [`column-name-mismatch`](../reference/rules/column-name-mismatch.md) | A column has no field of `R`, a field matches no column, or a later field takes its column. Fields match columns as `pgx.RowToStructByName` matches them: the `db` tag, else the name ignoring case and underscores, with the fields of embedded structs |
| [`column-type-mismatch`](../reference/rules/column-type-mismatch.md) | A field cannot hold every value of the column's type in the dialect: an `int32` for a `BIGINT`. Types the table does not know, interfaces and `pgtype` types are accepted |
| [`nullable-mismatch`](../reference/rules/nullable-mismatch.md) | A column can be NULL, and its field is not a pointer, `sql.Null*` or `pgtype` type. |
| [`redundant-optional`](../reference/rules/redundant-optional.md) | A column is never NULL, and its field is a pointer (off by default) |
| [`column-count-mismatch`](../reference/rules/column-count-mismatch.md) | `R` is `sqlty.NoRows` for a query with rows, one value such as `int64` for a query of several columns, or a struct for a composite type has another number of exported fields than the type |
| [`row-type-without-rows`](../reference/rules/row-type-without-rows.md) | `R` is a row type for a statement that returns no rows: use `sqlty.NoRows` |
| [`param-count-mismatch`](../reference/rules/param-count-mismatch.md) | `P` takes another number of parameters than the query, or a `pgxq`, pgx, `database/sql` or helper call passes another number of arguments than `P` |
| [`param-type-mismatch`](../reference/rules/param-type-mismatch.md) | A parameter of `P` cannot hold the placeholder's type, or an argument of a call is not of `P`'s kind: an `int` passes for an `int64`, a `string` does not |
| [`dynamic-query`](../reference/rules/dynamic-query.md) | The query of a `sqlty.SQL` conversion or a driver call is not a constant string, so it is not checked (off by default) |
| [`unused-ignore`](../reference/rules/unused-ignore.md) | A `// sqlty: ignore` comment suppresses nothing on its line |

A `// sqlty: ignore[rule, ...]` comment drops the findings of those rules on its line, and
`// sqlty: ignore` all of them, as `# sqlty: ignore` does in Python. A finding inside a
query of several lines counts on the line the query ends on, after its closing backtick:

```go
var Purge = sqlty.SQL[sqlty.NoRows, sqlty.NoParams](`DELETE FROM legacy_users`) // sqlty: ignore[unknown-table]
```

## Run it in golangci-lint

The analyzer is a golangci-lint [module plugin](https://golangci-lint.run/docs/plugins/module-plugins/).
`golangci-lint custom` builds a golangci-lint with it, from `.custom-gcl.yml`, with `path`
at the `go` directory of a checkout whose engine `make go-lib` built:

```yaml
version: v2.12.2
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
