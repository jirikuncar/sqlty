---
title: "SQLTy alternatives and comparisons"
description: "How SQLTy compares with typed SQL tools, ORMs, SQL linters and migration linters: pros, cons, when to use each and what SQLTy is missing."
keywords:
  - "SQLTy alternatives"
  - "typed SQL tools"
  - "SQL type checker comparison"
  - "Python SQL linter"
verified: "0.11.0"
---

# Comparisons

Each page compares SQLTy with one tool: a quick comparison table, where each is stronger,
which to choose, what SQLTy is missing, and the versions tested. Every page is checked again
for each SQLTy release.

## Typed SQL

| Tool | Language | How it types SQL |
|------|----------|------------------|
| [sqlc](vs-sqlc.md) | Go, Python and others | Generates code from schema and `.sql` files |
| [SQLx](vs-sqlx.md) | Rust | Query macros checked against a database at compile time |
| [asyncpg_typed](vs-asyncpg-typed.md) | Python | Declared types checked against the server on every call |
| [aiosql and PugSQL](vs-aiosql.md) | Python | Named queries from `.sql` files, untyped |
| [ioj/sqlty](vs-ioj-sqlty.md) | Go | Generates pgx code; unrelated to SQLTy despite the name |
| [pggen](vs-pggen.md) | Go | Generates pgx code from `.sql` files and a live database |
| [scany and sqlx](vs-scany-sqlx.md) | Go | Scan rows into structs at runtime |
| [SafeQL](vs-safeql.md) | TypeScript | An ESLint rule that asks a live PostgreSQL |
| [PgTyped](vs-pgtyped.md) | TypeScript | Generates query types by preparing each query on PostgreSQL |
| [sqlx-ts](vs-sqlx-ts.md) | TypeScript | A CLI that checks `sql` tags against a live database |
| [Other languages](vs-other-languages.md) | Java, Kotlin, Scala, Haskell, Rust, Gleam | jOOQ, SQLDelight, doobie, postgresql-typed, Cornucopia, Squirrel |

## ORMs and query builders

| Tool | How SQLTy fits |
|------|----------------|
| [SQLAlchemy](vs-sqlalchemy.md) | Checks the raw SQL you run through `text()` |
| [Django ORM](vs-django.md) | Checks the raw SQL you run through `connection.cursor()` |
| [bob](vs-bob.md) | Go: checks raw SQL constants instead of a generated ORM |
| [go-jet](vs-go-jet.md) | Go: checks raw SQL constants instead of a query builder |
| [Kysely](vs-kysely.md) | TypeScript: checks raw SQL templates instead of a query builder |
| [Prisma TypedSQL](vs-prisma-typedsql.md) | TypeScript: checks raw SQL templates beside the ORM, with no database |

## SQL linters and libraries

| Tool | What it checks |
|------|----------------|
| [sqruff](vs-sqruff.md) | Style and formatting of `.sql` files; SQLTy runs its rules on Python strings |
| [SQLFluff](vs-sqlfluff.md) | Style of `.sql` files and dbt models |
| [sqlglot](vs-sqlglot.md) | A parser and transpiler that annotates SQL types |
| [Inline SQL](vs-inline-sql.md) | SQL highlighting and basic checks in VS Code |
| [sqlvet](vs-sqlvet.md) | Names and syntax of raw SQL in Go calls |

## Migration linters

| Tool | What it checks |
|------|----------------|
| [Squawk](vs-squawk.md) | PostgreSQL migration files, one at a time |
| [MigrationPilot](vs-migrationpilot.md) | PostgreSQL migration files, with explanations of each lock |
| [pgdeadbolt](vs-pgdeadbolt.md) | PostgreSQL migration files, with suggested rewrites |
