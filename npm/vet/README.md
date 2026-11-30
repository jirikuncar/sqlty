<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-dark.svg">
    <img src="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-light.svg" alt="SQLTy" width="300">
  </picture>
</h1>

The `sqlty-vet` executable for SYSTEM: the go vet tool that checks each `sqlty.SQL[R, P]`
query of a Go module against its schema, with no database. The
[sqlty go vet action](https://github.com/jirikuncar/sqlty/tree/main/go) installs it in
GitHub Actions, and `brew install jirikuncar/sqlty/sqlty-vet` elsewhere.

```console
go vet -vettool=$(which sqlty-vet) ./...
```

Documentation: <https://sqlty.kuncar.dev/recipes/go/>
