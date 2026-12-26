---
title: "SQLTy vs Prisma TypedSQL: raw SQL beside an ORM"
description: "SQLTy vs Prisma TypedSQL: typed functions generated from .sql files by asking the database, or raw SQL templates checked against your schema with no database."
keywords:
  - "Prisma TypedSQL alternative"
  - "TypedSQL"
  - "Prisma raw SQL"
  - "queryRawTyped"
  - "typed SQL TypeScript"
verified: "0.10.0"
---

# SQLTy vs Prisma TypedSQL

Both type the raw SQL that sits beside an ORM. [Prisma TypedSQL](https://www.prisma.io/docs/orm/prisma-client/using-raw-sql/typedsql)
reads `.sql` files from `prisma/sql/`, asks the database to describe each query during
`prisma generate --sql`, and generates a typed function for `$queryRawTyped`. SQLTy's
[ESLint plugin](recipes/eslint.md) checks raw SQL templates against your schema files, with no
database.

## Quick comparison

The rows below are the same 12 queries on one schema.

| | Prisma 7.10 TypedSQL | [SQLTy ESLint plugin](recipes/eslint.md) 0.10 |
|---|---|---|
| Status | Preview feature (`previewFeatures = ["typedSql"]`) | Released |
| Where queries live | One query per `.sql` file in `prisma/sql/` | `sql` templates next to their call |
| Needs a database | Yes, to generate | No |
| Column from the outer side of a `LEFT JOIN` | `string`, though the join makes it nullable | `string \| null` |
| `count(...)`, `coalesce(name, '')` | `bigint \| null`, `string \| null` | Non-null, as the driver returns them |
| Enums | `$DbEnums["mood"]` | A union of the labels (next release) |
| Rules beyond types | Errors the database reports | Over 80 |

## Where SQLTy is stronger

- No database to generate or check.
- Nullability through joins and expressions.
- Queries stay inline at their call, and Python and Go share the schema.

## Where Prisma TypedSQL is stronger

- It fits a Prisma project: one client, one `generate`, `bigint` and `Decimal` from Prisma's
  runtime.
- The database decides the types.

## Which should you choose?

In a Prisma project, TypedSQL is the natural first step for the few raw queries. Choose SQLTy for
raw SQL with postgres.js, node-postgres, mysql2 or better-sqlite3, or when generating against a
database is a burden.

## What SQLTy is missing

- A reader for `schema.prisma`. SQLTy needs SQL DDL, which `prisma migrate diff --script` prints.
- Checks of `$queryRaw` templates, before the next release (`driver: "prisma"`), and of `$queryRawTyped`
  calls.

## Common questions

### Can SQLTy read a Prisma schema?

Not `schema.prisma` itself. Point it at Prisma's migration directory, whose `migration.sql`
files are the DDL, with `migrationsDir`.

## Sources

- [Prisma TypedSQL docs](https://www.prisma.io/docs/orm/prisma-client/using-raw-sql/typedsql), which
  still ask for the preview flag (2026-12-10); `prisma` 7.10.1, the latest stable release, on PostgreSQL 16 (2026-11-29)
- The same 12 queries through `@sqlty/eslint-plugin` built from main (2026-12-10)
