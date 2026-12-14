---
title: Install SQLTy for Go
description: Add the SQLTy Go module to your project, then check every query against your schema with sqlty-vet under go vet, locally and in GitHub Actions.
---

# Install SQLTy for Go

`sqlty.SQL[R, P]` types a query string with its row struct and parameters, and
`sqlty-vet` checks it against your schema under `go vet`. No code is generated and no
database is needed.

!!! warning "Preview"
    The Go module works with any release. `sqlty-vet` asks the `sqlty` executable from
    the next release on; until then, build both from a checkout as below.

## 1. Add the module

```bash
go get github.com/jirikuncar/sqlty/go
```

It needs Go 1.26 or newer, and gives `sqlty.SQL` and `pgxq`, which runs the queries with
pgx v5. Neither needs the engine.

## 2. Point it at your schema

Put a `sqlty.toml` next to `go.mod`.

`sqlty.toml`:

```toml
schema = "schema.sql"
```

The analyzer reads the nearest `sqlty.toml`, or `[tool.sqlty]` in a `pyproject.toml`,
above each Go file. See [Configuration](../reference/configuration.md).

## 3. Install sqlty-vet

From the next release, `sqlty-vet` asks the `sqlty` executable of its own version, on
macOS, Linux and Windows. Homebrew installs both; name both, as Homebrew trusts only the
formulae you name:

```bash
brew install jirikuncar/sqlty/sqlty jirikuncar/sqlty/sqlty-vet
```

Or pin `sqlty-vet` in `go.mod`, next to a `sqlty` from npm or PyPI:

```bash
go get -tool github.com/jirikuncar/sqlty/go/cmd/sqlty-vet@v0.10.0
npm i -g @sqlty/cli@0.10.0   # or: uv tool install sqlty==0.10.0
```

A release runs on Go 1.26 up to the newest Go of its day. `go vet` rejects every package
of a newer Go than built the tool, so after a Go release, take the next SQLTy release or
build it from a checkout.

Until then, build both from a checkout, which needs Go and a
[Rust toolchain](https://rustup.rs/), and put `rust/target/release` on `PATH`:

```bash
git clone https://github.com/jirikuncar/sqlty.git
cd sqlty
make go-vet   # builds rust/target/release/sqlty and rust/target/go/sqlty-vet
```

## 4. Check

```bash
go vet -vettool=$(which sqlty-vet) ./...   # or $(go tool -n sqlty-vet)
```

Each finding names its rule, such as `[unknown-column]` or `[nullable-mismatch]`, and
fails `go vet`. [Go (go vet and golangci-lint)](../recipes/go.md) lists the rules, the
golangci-lint plugin and the `jirikuncar/sqlty/go` GitHub Action, which installs
`sqlty-vet` and runs it on the pull request from the next release on.

## Common questions

### Why does sqlty-vet need `sqlty`?

The engine is Rust. Linking it through `cgo` would take a C toolchain and a library of
hundreds of megabytes per platform, which a Go module cannot hold, so `sqlty-vet` is plain
Go and asks `sqlty`, as the Go API of esbuild asks its executable. Each `go vet` package process
starts one `sqlty`.

### Does the Go module need `cgo`?

No. The module, `sqlty-vet` and the golangci-lint plugin are plain Go.

### Which databases does the analyzer support?

PostgreSQL with pgx v5, and PostgreSQL, MySQL and SQLite with `database/sql`. A query run
as `string(q)` through pgx's `conn.Query`, `QueryRow`, `Exec` or `Batch.Queue`, or through
`database/sql`'s `Query`, `QueryRow`, `Exec` and their `Context` forms, or through sqlx and
scany, is checked too.
