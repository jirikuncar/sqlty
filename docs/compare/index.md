---
title: "SQLTy alternatives and comparisons"
description: "How SQLTy compares with typed SQL tools, ORMs, SQL linters and migration linters: pros, cons, when to use each and what SQLTy is missing."
keywords:
  - "SQLTy alternatives"
  - "typed SQL tools"
  - "SQL type checker comparison"
  - "Python SQL linter"
verified: "0.9.0"
---

# Comparisons

Each page compares SQLTy with one tool: a quick comparison table, where each is stronger,
which to choose, what SQLTy is missing, and the versions tested. Every page is checked again
for each SQLTy release.

## Typed SQL

| Tool | Language | How it types SQL |
|------|----------|------------------|
| [sqlc](sqlc.md) | Go, Python and others | Generates code from schema and `.sql` files |
| [SQLx](sqlx.md) | Rust | Query macros checked against a database at compile time |
| [asyncpg_typed](asyncpg-typed.md) | Python | Declared types checked against the server on every call |
| [aiosql and PugSQL](aiosql.md) | Python | Named queries from `.sql` files, untyped |
| [ioj/sqlty](ioj-sqlty.md) | Go | Generates pgx code; unrelated to SQLTy despite the name |
| [Other languages](other-languages.md) | Java, Kotlin, Scala, Haskell, Rust, Gleam | jOOQ, SQLDelight, doobie, postgresql-typed, Cornucopia, Squirrel |

## ORMs

| Tool | How SQLTy fits |
|------|----------------|
| [SQLAlchemy](sqlalchemy.md) | Checks the raw SQL you run through `text()` |
| [Django ORM](django.md) | Checks the raw SQL you run through `connection.cursor()` |

## SQL linters and libraries

| Tool | What it checks |
|------|----------------|
| [sqruff](sqruff.md) | Style and formatting of `.sql` files; SQLTy runs its rules on Python strings |
| [SQLFluff](sqlfluff.md) | Style of `.sql` files and dbt models |
| [sqlglot](sqlglot.md) | A parser and transpiler that annotates SQL types |
| [Inline SQL](inline-sql.md) | SQL highlighting and basic checks in VS Code |

## Migration linters

| Tool | What it checks |
|------|----------------|
| [Squawk](squawk.md) | PostgreSQL migration files, one at a time |
| [MigrationPilot](migrationpilot.md) | PostgreSQL migration files, with explanations of each lock |
| [pgdeadbolt](pgdeadbolt.md) | PostgreSQL migration files, with suggested rewrites |
