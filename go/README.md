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
| `.../go/engine` | The SQLTy engine, linked from `rust/target/release/libsqlty_ffi.a` |

`sqlty` and `pgxq` need no engine. The analyzer links it as a static library: `sqlty-vet`
comes prebuilt (`brew install jirikuncar/sqlty/sqlty-vet`, macOS and Linux with glibc 2.35
or newer), and from a checkout of this repository:

```console
make go-vet       # build the engine and rust/target/go/sqlty-vet, go vet the example
make go-test      # the analyzer's tests
```

In GitHub Actions, `uses: jirikuncar/sqlty/go@vX.Y.Z` installs `sqlty-vet` and runs it
under `go vet`.

Languages: [Python](https://sqlty.kuncar.dev/installation/python/), [TypeScript and JavaScript](https://sqlty.kuncar.dev/installation/typescript/),
[Go](https://sqlty.kuncar.dev/installation/go/) (preview).

Guide: [Go (go vet and golangci-lint)](https://sqlty.kuncar.dev/recipes/go/). Releases are
tagged `go/vX.Y.Z`, as Go requires of a module in a subdirectory.
