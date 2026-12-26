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

Both type the raw SQL that sits beside an ORM. [Prisma TypedSQL](https://www.prisma.io/docs/orm/v7/prisma-client/using-raw-sql/typedsql)
reads `.sql` files from `prisma/sql/`, asks the database to describe each query during
`prisma generate --sql`, and generates a typed function for `$queryRawTyped`. SQLTy's
[ESLint plugin](recipes/eslint.md) checks raw SQL templates against your schema files, with no
database.

TypedSQL is a Prisma 7 feature: [Prisma 8 has none](#prisma-8-has-no-typedsql).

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

## Prisma 8 has no TypedSQL

Prisma 8, npm's `latest` since December 2026, lists TypedSQL as
[not available](https://www.prisma.io/docs/orm/coming-from-prisma-orm-7). Its raw SQL is a
[`db.raw.sql` template](https://www.prisma.io/docs/orm/reference/raw-queries) whose result
columns you declare:

```ts
const plan = db.raw.sql`SELECT u.id, p.title FROM users u LEFT JOIN posts p ON p.user_id = u.id`
  .returnsRow({ id: "pg/int8@1", title: { codecId: "pg/text@1", nullable: true } })
  .build();
const rows = await db.query(plan);
```

The declaration gives the rows their types, and no step compares it with the query: a column the
result lacks fails when the query runs, and leaving out `nullable` in the join above is not
reported. SQLTy's plugin doesn't read these templates either.

## Which should you choose?

In a Prisma 7 project, TypedSQL is the natural first step for the few raw queries. Choose SQLTy for
raw SQL with postgres.js, node-postgres, mysql2 or better-sqlite3, or when generating against a
database is a burden.

## What SQLTy is missing

- A reader for `schema.prisma`. SQLTy needs SQL DDL, which `prisma migrate diff --script` prints.
- Checks of `$queryRaw` and `$queryRawTyped` calls, and of the columns `returnsRow` declares in
  Prisma 8.

## Common questions

### Can SQLTy read a Prisma schema?

Not `schema.prisma` itself. Point it at Prisma's migration directory, whose `migration.sql`
files are the DDL, with `migrationsDir`.

## Sources

- [Prisma 7 TypedSQL docs](https://www.prisma.io/docs/orm/v7/prisma-client/using-raw-sql/typedsql), which
  still ask for the preview flag (2026-12-10); `prisma` 7.10.1 on PostgreSQL 16 (2026-11-29)
- Prisma 8 docs, [Coming from Prisma ORM 7](https://www.prisma.io/docs/orm/coming-from-prisma-orm-7) and
  [raw queries](https://www.prisma.io/docs/orm/reference/raw-queries), and the published `prisma` and
  `@prisma/orm-postgres` 8.0.1 packages (2026-12-26); read, not run
- The same 12 queries through `@sqlty/eslint-plugin` built from main (2026-12-10)
