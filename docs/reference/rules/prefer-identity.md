---
order: 458
group: "schema-style"
severity: "ignore"
fixable: false
summary: "Migration declares a serial column or a key narrower than `bigint`"
origin: "Migration"
---

# prefer-identity

Default severity: **ignore**

## What it does

Reports a new column of a `serial` type, and a new primary key or identity column
of type `smallint` or `integer`.

```toml
[tool.sqlty.rules]
prefer-identity = "warn"
```

```sql migration
-- error: [prefer-identity] "`id` is `serial`, whose sequence needs grants of its own and is shared by `CREATE TABLE ... LIKE` copies: declare it `BIGINT GENERATED ALWAYS AS IDENTITY` (PostgreSQL 10 or later)"
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT NOT NULL);
-- error: [prefer-identity] "key `id` is `integer`, which runs out at 2147483647: declare it `BIGINT GENERATED ALWAYS AS IDENTITY` (PostgreSQL 10 or later)"
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id BIGINT NOT NULL);
```

## Why is this bad?

A `serial` column is an `integer` with a default from a sequence of its own: the
sequence needs its own grants, and a `CREATE TABLE ... LIKE` copy shares it. An
`integer` key runs out at 2147483647, and widening it later rewrites the table and
every foreign key to it under an `ACCESS EXCLUSIVE` lock.

## How to fix

Declare keys `BIGINT GENERATED ALWAYS AS IDENTITY`, which PostgreSQL 10 and later
support:

```toml
[tool.sqlty.rules]
prefer-identity = "warn"
```

```sql migration
-- error:
CREATE TABLE users (id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY, email TEXT NOT NULL);
```

## Configuration

Off by default: it reports a house style, not SQL that fails or blocks, so a
team turns it on alone, or with every [schema style](../../migration-safety.md#house-style) rule:

```toml
[tool.sqlty.rules]
schema-style = "warn"
prefer-identity = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing tables are never reported. `-- sqlty: ignore[prefer-identity]` on the first line of a statement, or alone on its line above the statement, drops it.
