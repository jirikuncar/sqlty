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
| Drivers | `database/sql` and pgx (scany); `database/sql` (sqlx) | pgx v5 through `pgxq` and direct pgx calls; `database/sql` calls |
| Named parameters | sqlx `:name` | Not yet |
| `IN` lists | `sqlx.In` | `= ANY($1)` |
| Nested structs | scany: nested and prefixed | Embedded by value, as pgx |

## Where SQLTy is stronger

- Mismatches are caught statically, with no test needed for each query.
- Types and nullability are checked, not only names.

## Where scany and sqlx are stronger

- Any database, and scanning rows into structs on `database/sql`.
- Named parameters, `In` expansion and nested structs.

## Which should you choose?

Keep scany or sqlx if you are on `database/sql`; SQLTy checks the queries you pass to
`database/sql` itself. On pgx v5, `pgxq` scans rows into the same structs that SQLTy checks.

## What SQLTy is missing

- Checks of scany and sqlx calls, and named parameters.

## Common questions

### Does SQLTy check scany or sqlx calls?

Not yet. It checks queries run through `pgxq`, pgx's own `Query`, `QueryRow`, `Exec` and
`Batch.Queue`, and `database/sql`'s `Query`, `QueryRow` and `Exec`.

## Sources

- scany 2.1.4 README and `dbscan`; jmoiron/sqlx 1.4.0 `bind.go`, `named.go`, `sqlx.go`
