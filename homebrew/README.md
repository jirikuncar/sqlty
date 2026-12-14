<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-dark.svg">
    <img src="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-light.svg" alt="SQLTy" width="300">
  </picture>
</h1>

The Homebrew tap of [SQLTy](https://github.com/jirikuncar/sqlty), for macOS and Linux.

| Formula | What it does |
|---------|--------------|
| `sqlty` | Types and lints raw SQL in Python: row and parameter types from your SQL and schema, no ORM or database needed |
| `sqlty-vet` | Checks raw SQL in Go code against the schema under `go vet`, asking `sqlty` |

```console
brew install jirikuncar/sqlty/sqlty
brew install jirikuncar/sqlty/sqlty-vet
```

The full name taps this repository and trusts only that formula, so install `sqlty` with
`sqlty-vet`, which depends on it.

```console
sqlty check                            # check the SQL in your Python strings against the schema
sqlty rewrite                          # wrap query strings as SQL[T](...) with their row types
go vet -vettool=$(which sqlty-vet) ./...
```

`brew upgrade sqlty sqlty-vet` moves to the latest release. Each SQLTy release rewrites the
formulae here, so open issues and pull requests in
[jirikuncar/sqlty](https://github.com/jirikuncar/sqlty) instead.

Languages: [Python](https://sqlty.kuncar.dev/installation/python/), [TypeScript and JavaScript](https://sqlty.kuncar.dev/installation/typescript/),
[Go](https://sqlty.kuncar.dev/installation/go/) (preview).

Documentation: <https://sqlty.kuncar.dev/>
