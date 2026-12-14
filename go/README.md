# SQLTy for Go (preview)

Typed raw SQL for Go, checked against your schema in `go vet` and golangci-lint, with no
generated code and no database.

```go
var GetUser = sqlty.SQL[User, func(email string)](`
	SELECT id, email, name, created_at FROM users WHERE email = $1`)

user, err := pgxq.One(ctx, conn, GetUser, "ada@example.com") // user is User
```

| Package | What it is |
|---------|------------|
| `github.com/jirikuncar/sqlty/go` | `SQL[R, P]`, `NoParams`, `NoRows`: types only, no dependencies at run time |
| `.../go/pgxq` | `All`, `One`, `Exec`, `Each` and the `Queue*` batch helpers with pgx v5 |
| `.../go/analyzer` | The `go/analysis` analyzer |
| `.../go/cmd/sqlty-vet` | The analyzer for `go vet -vettool` |
| `.../go/golangci` | The analyzer as a golangci-lint module plugin |
| `.../go/engine` | Asks the `sqlty` executable on `PATH` (`sqlty service`) |

Everything is plain Go. The analyzer asks the `sqlty` executable of its own version:
`brew install jirikuncar/sqlty/sqlty jirikuncar/sqlty/sqlty-vet` installs both, and from a checkout of this
repository:

```console
make go-vet       # build sqlty and rust/target/go/sqlty-vet, go vet the example
make go-test      # the analyzer's tests
```

In GitHub Actions, `uses: jirikuncar/sqlty/go@vX.Y.Z` installs `sqlty-vet` and `sqlty`
and runs `go vet`.

Languages: [Python](https://sqlty.kuncar.dev/installation/python/), [TypeScript and JavaScript](https://sqlty.kuncar.dev/installation/typescript/),
[Go](https://sqlty.kuncar.dev/installation/go/) (preview).

Guide: [Go (go vet and golangci-lint)](https://sqlty.kuncar.dev/recipes/go/). Releases are
tagged `go/vX.Y.Z`, as Go requires of a module in a subdirectory.
