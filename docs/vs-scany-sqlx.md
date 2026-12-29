---
title: "SQLTy vs scany and sqlx: checked struct scanning"
description: "SQLTy for Go vs scany and jmoiron/sqlx: struct scanning that fails at runtime on a mismatch, or the same structs checked in go vet against schema files."
keywords:
  - "scany"
  - "jmoiron/sqlx"
  - "Go struct scanning"
  - "typed SQL Go"
  - "go vet SQL"
verified: "0.10.0"
---

# SQLTy vs scany and sqlx

[scany](https://github.com/georgysavva/scany) and [jmoiron/sqlx](https://github.com/jmoiron/sqlx)
scan rows into your structs at runtime. A missing or misnamed column is an error when the query
runs. SQLTy checks the same structs against the query in `go vet`, before the code runs. They
complement each other: SQLTy checks, the scanner runs.

## Quick comparison

| | scany 2.1 / sqlx 1.4 | [SQLTy for Go](recipes/go.md) (preview) |
|---|---|---|
| When a mismatch shows | At runtime ("missing destination name") | In `go vet` |
| Drivers | `database/sql` and pgx (scany); `database/sql` (sqlx) | pgx v5 through `pgxq` and direct pgx calls; `database/sql`, sqlx and scany calls |
| Named parameters | sqlx `:name` | sqlx `:name`, checked against the struct fields or map keys |
| `IN` lists | `sqlx.In` | `sqlx.In`, checked with its result; `= ANY($1)` in a typed query |
| Nested structs | Nested and embedded, prefixed with the field name | The same names, checked for each column |

## Where SQLTy is stronger

- Mismatches are caught statically, with no test needed for each query.
- Types and nullability are checked, not only names.

## Where scany and sqlx are stronger

- Any database, and scanning rows into structs on `database/sql`.
- `In` expansion, and any function as a `NameMapper`.

## Which should you choose?

Use both: keep scany or sqlx to scan rows, and SQLTy checks their calls. On pgx v5, `pgxq`
also scans rows into the same structs that SQLTy checks.

## What SQLTy is missing

- Statements held in a struct field, and structs without tags under a `NameMapper` or scany
  `WithFieldNameMapper` of your own.

## Common questions

### Does SQLTy check scany or sqlx calls?

Yes. It checks the arguments of sqlx's `Get`, `Select`, `Queryx`, `QueryRowx`, `MustExec`,
`NamedExec` and `NamedQuery`, of its prepared statements and `sqlx.In`, and of scany's `Get`
and `Select`, and the struct each `Get` and `Select` scans into, named as each library names
fields.

## Sources

- scany 2.1.4 README and `dbscan`; jmoiron/sqlx 1.4.0 `bind.go`, `named.go`, `sqlx.go`
