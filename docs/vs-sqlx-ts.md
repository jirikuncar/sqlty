---
title: "SQLTy vs sqlx-ts: checked SQL in TypeScript"
description: "SQLTy vs sqlx-ts: SQL tags checked and typed against a live database, or checked against your schema files in ESLint with no database."
keywords:
  - "sqlx-ts alternative"
  - "sqlx-ts"
  - "SQLx for TypeScript"
  - "compile-time checked SQL"
  - "typed SQL TypeScript"
verified: "0.11.0"
---

# SQLTy vs sqlx-ts

Both bring the idea of Rust's SQLx to TypeScript: raw SQL in `sql` tags, checked before it runs.
[sqlx-ts](https://github.com/JasonShin/sqlx-ts) is a Rust CLI that checks each query against a
live PostgreSQL, MySQL or SQLite database and can generate types. SQLTy's
[ESLint plugin](recipes/eslint.md) checks against your schema files.

## Quick comparison

The rows below are the same 12 queries on one PostgreSQL schema.

| | sqlx-ts 0.49 | [SQLTy ESLint plugin](recipes/eslint.md) 0.11 |
|---|---|---|
| Needs a database | Yes | No |
| Databases | PostgreSQL, MySQL, SQLite | PostgreSQL, MySQL, SQLite |
| Runs as | Its own CLI | An ESLint rule, in the editor and CI |
| `BIGSERIAL` column | `unknown` | `string`, as postgres.js and node-postgres return it |
| Column from the outer side of a `LEFT JOIN` | `string`, though the join makes it nullable | `string \| null` |
| `sum(id)` over all rows | `number`, though it is `NULL` on no rows | `string \| null` |
| `id = ANY($1)` parameter | `boolean` | An array |
| `count(*)` without an alias | Stops generation (E009) | Typed as `count` |

## Where SQLTy is stronger

- No database, and more accurate types on the 12 queries: big integers, outer joins, aggregates
  and arrays.
- Lint rules beyond what the database rejects.

## Where sqlx-ts is stronger

- The live database answers every check, including extensions and functions.
- It runs without ESLint.

## Which should you choose?

Choose sqlx-ts if a database is always there at build time and you want a standalone CLI.
Choose SQLTy for checks with nothing running, in the editor as you type.

## What SQLTy is missing

- A standalone command for TypeScript files: TypeScript is checked through ESLint.

## Common questions

### Is SQLTy related to Rust's SQLx?

No. [SQLTy vs SQLx](vs-sqlx.md) compares SQLTy with SQLx itself.

## Sources

- [sqlx-ts](https://github.com/JasonShin/sqlx-ts) 0.49.0, the latest release (2026-12-10), on
  PostgreSQL 16 (2026-11-29)
- The same 12 queries through `@sqlty/eslint-plugin` built from main (2026-12-10), rechecked with 0.11.0 (2026-12-11)
