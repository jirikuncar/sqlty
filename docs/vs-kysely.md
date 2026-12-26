---
title: "SQLTy vs Kysely: raw SQL or a query builder"
description: "SQLTy vs Kysely: the same queries as a TypeScript query builder, or as raw SQL templates checked against your schema files with nothing compiled at runtime."
keywords:
  - "Kysely alternative"
  - "Kysely"
  - "type-safe query builder"
  - "raw SQL TypeScript"
  - "typed SQL TypeScript"
verified: "0.11.0"
---

# SQLTy vs Kysely

Both give TypeScript typed rows. [Kysely](https://github.com/kysely-org/kysely) is a query
builder: you write `db.selectFrom('person').select('id')`, `tsc` checks it against a `Database`
interface, and Kysely compiles it to SQL on every `execute()`. SQLTy keeps the SQL as you wrote
it in a `sql` tagged template and its [ESLint plugin](recipes/eslint.md) checks it against your
schema files. Nothing is built at runtime.

## Quick comparison

| | Kysely 0.29 | [SQLTy ESLint plugin](recipes/eslint.md) 0.11 |
|---|---|---|
| You write | TypeScript method chains | SQL |
| Checked by | `tsc`, against a hand-written or generated `Database` interface | ESLint, against `CREATE TABLE` files |
| Runtime cost | Builds the query on each `execute()`: 2.2 µs for a basic select, 13.9 µs with function calls | None: the string goes to the driver as is |
| Dynamic queries | First class: conditional `where`, reusable fragments | Row types for fixed templates only |
| Dialects | PostgreSQL, MySQL, SQLite, MSSQL, PGlite and community dialects | PostgreSQL, MySQL, SQLite, MariaDB, CockroachDB |
| Schema | Your interface, or `kysely-codegen` against a live database | A schema dump or migrations |
| Rules beyond types | What the type system expresses | Over 80, such as joins on the wrong key and fan-out aggregates |

## Where SQLTy is stronger

- Nothing runs between your code and the driver.
- The SQL is the source: paste it into `psql`, read it in `EXPLAIN` and in logs, review it as SQL.
- Checks types cannot express: a join of two unrelated keys
  ([`foreign-key-mismatch`](reference/rules/foreign-key-mismatch.md)), a nullable subquery
  written to a `NOT NULL` column ([`nullable-write`](reference/rules/nullable-write.md)), and a
  `SELECT *` join whose columns of the same name overwrite each other in the row
  ([`duplicate-column`](reference/rules/duplicate-column.md)).
- One schema, read from DDL, for TypeScript, Python and Go; no interface to keep in sync.

## Where Kysely is stronger

- Queries assembled from parts at runtime: optional filters, reusable fragments, generic helpers.
- MSSQL and PGlite, and an ecosystem of plugins and dialects.

## Which should you choose?

Choose Kysely if your queries are built from parts at runtime, or your team prefers TypeScript to
SQL. Choose SQLTy if your queries are fixed SQL you want to read and review as SQL, or the same
tables are queried from Python or Go. In a Kysely codebase, SQLTy can check the raw queries of
Kysely's own `sql` tag.

## What SQLTy is missing

- Row types for templates that interpolate a fragment, so dynamic queries are not typed.
- MSSQL.

## Common questions

### Is raw SQL less safe than a query builder?

Not when it is checked. A misspelled column or a wrong parameter type is an ESLint error with the
line, and every interpolated value is a bound parameter, never spliced into the SQL.

### How much does Kysely's compile step cost?

From 2.2 to 13.9 µs per `execute()` on Node for the queries of its docs. That is small next to a
database round trip, but it is paid on every call.

## Sources

- [Kysely](https://github.com/kysely-org/kysely) 0.29.9, the latest release (2026-12-10): the 40
  examples of its docs, rewritten as raw SQL templates and as Python strings, and the compile
  time of three of them, compiled in a loop on Node (2026-11-27)
- The same templates through `@sqlty/eslint-plugin` built from main (2026-12-10), rechecked with 0.11.0 (2026-12-11)
