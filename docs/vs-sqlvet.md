---
title: "SQLTy vs sqlvet: checking raw SQL in Go"
description: "SQLTy for Go vs sqlvet: both check raw SQL in Go code against a schema without a database. SQLTy also checks types, nullability and call arguments."
keywords:
  - "sqlvet"
  - "Go SQL linter"
  - "raw SQL Go"
  - "go vet SQL"
  - "SQL static analysis Go"
verified: "0.10.0"
---

# SQLTy vs sqlvet

Both statically check raw SQL in Go code against a schema file, with no database.
[sqlvet](https://github.com/houqp/sqlvet) checks syntax, table and column names and `INSERT`
column counts in `database/sql`, sqlx, gorm and gorp calls. SQLTy checks the same, plus row and
parameter types, nullability and call arguments, as a `go vet` analyzer.

## Quick comparison

| | sqlvet 1.2 | [SQLTy for Go](recipes/go.md) (preview) |
|---|---|---|
| Runs as | Its own CLI | `go vet` analyzer, golangci-lint plugin |
| Calls checked | `database/sql`, sqlx, gorm, gorp | pgx v5, `database/sql`, sqlx, scany |
| Names, syntax | Yes | Yes, with did-you-mean |
| Row and argument types | No (a TODO in its README) | Yes |
| Schema | One DDL file | DDL files, directories, migrations |
| Dialects | PostgreSQL syntax | PostgreSQL, MySQL, SQLite |
| Rules | About 5 | Over 80 |

## Where SQLTy is stronger

- Types, nullability and argument checks, in `go vet` with positions inside the SQL string.
- Migrations as the schema.

## Where sqlvet is stronger

- It checks gorm and gorp calls.

## Which should you choose?

On pgx, `database/sql`, sqlx or scany, choose SQLTy. On gorm, sqlvet works today.

## What SQLTy is missing

- gorm and gorp calls.

## Common questions

### Can sqlvet and SQLTy run together?

Yes. sqlvet is its own CLI and SQLTy runs under `go vet`, so a project can run both.

## Sources

- [sqlvet](https://github.com/houqp/sqlvet) 1.2.0 README
