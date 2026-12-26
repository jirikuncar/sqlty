---
title: "SQLTy vs SafeQL: typed SQL in ESLint, no database"
description: "SQLTy vs SafeQL: both check SQL tagged templates in ESLint and write the row type. SafeQL asks a PostgreSQL database; SQLTy reads your schema files."
keywords:
  - "SafeQL alternative"
  - "SafeQL"
  - "ESLint SQL"
  - "typed SQL TypeScript"
  - "postgres.js types"
verified: "0.10.0"
---

# SQLTy vs SafeQL

Both run inside ESLint, check the SQL of `sql` tagged templates, and write the row type after
the tag with `eslint --fix`. [SafeQL](https://github.com/ts-safeql/safeql) asks PostgreSQL what
each query returns: a database you run, or a shadow database it builds from your migrations.
[`@sqlty/eslint-plugin`](recipes/eslint.md) works the types out from your `.sql` schema files and
never connects. Its options follow SafeQL's, so a configuration moves over with few changes.

## Quick comparison

| | SafeQL 5.4 | [SQLTy ESLint plugin](recipes/eslint.md) 0.10 |
|---|---|---|
| Types come from | A live PostgreSQL, or a shadow database built from `migrationsDir` | `CREATE TABLE` files or a migrations directory; no database |
| Databases | PostgreSQL | PostgreSQL, MySQL, SQLite |
| Drivers | postgres.js, node-postgres, Slonik, Sequelize, Kysely, Prisma, Vercel Postgres | postgres.js, node-postgres, mysql2, better-sqlite3; Prisma and Slonik (next release) |
| Enum columns | A union of the labels | A union of the labels (next release; `string` in 0.10) |
| `json_build_object(...)` | The object's shape | The object's shape (next release; `unknown` in 0.10) |
| `${'abc'}` for an integer | Error | `param-type-mismatch`, with type information (next release) |
| Rules beyond types | Types and syntax | Over 80: fan-out aggregates, chasm joins, ungrouped columns, literals no row matches |
| Other languages | None | Python and Go on the same schema |

## Where SQLTy is stronger

- No database in CI, pre-commit or the editor: nothing to start, seed or keep migrated.
- MySQL and SQLite, with the mysql2 and better-sqlite3 drivers.
- Checks a database accepts: on the same 22 queries, SQLTy also reported a `sum` per group that
  two joins fan out (`fanout-aggregate`, `chasm-join`) and, with
  [`entity-mismatch`](reference/rules/entity-mismatch.md) on, a join of two primary keys.
- One schema and one configuration for the TypeScript, Python and Go code of a repository.

## Where SafeQL is stronger

- The database is the oracle: every extension, view and function is typed right without
  modeling it.
- More client libraries, and the shadow database runs your real migrations.
- A longer track record. SQLTy's plugin first shipped in 0.10.

## Which should you choose?

Choose SafeQL if you are PostgreSQL only, a database is already part of your lint step, and you
rely on extensions or functions a static checker does not know. Choose SQLTy if the lint step
should need no database, you use MySQL or SQLite, or Python or Go code shares the schema.

## What SQLTy is missing

- Sequelize and Kysely as drivers of their own; a check of the row schema given to Slonik's `sql.type`.
- Row types for templates that interpolate a fragment or a `sql(list)` helper; their names are
  still checked.

## Common questions

### Can I run both?

Yes. They are separate ESLint rules, but only one of them should write the row type: set
SQLTy's `enforceType` to `suggest`, or leave SafeQL's `targets` out of the files SQLTy types.

### Does SQLTy need my migrations?

It needs the `CREATE TABLE` statements, from a schema dump or a `migrationsDir` it replays in
name order.

## Sources

- [SafeQL](https://github.com/ts-safeql/safeql) docs and `@ts-safeql/eslint-plugin` 5.4.5, the
  latest release (2026-12-10), with postgres.js on PostgreSQL 16 (2026-11-26)
- The same 22 queries through `@sqlty/eslint-plugin` 0.10.0 and main (2026-12-10)
