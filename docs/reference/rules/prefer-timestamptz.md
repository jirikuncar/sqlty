---
order: 462
group: "schema-style"
severity: "ignore"
fixable: true
summary: "Migration declares a timestamp column without a time zone"
origin: "Migration"
---

# prefer-timestamptz

Default severity: **ignore**

## What it does

Reports a new column of type `timestamp` or `timestamp without time zone`,
arrays included, in `CREATE TABLE`, `ADD COLUMN` and `ALTER COLUMN ... TYPE`.

```toml
[tool.sqlty.rules]
prefer-timestamptz = "warn"
```

```sql migration
-- error: [prefer-timestamptz] "`created_at` is `timestamp`, a time without its zone that each session reads in its own: declare it `TIMESTAMPTZ`"
CREATE TABLE events (id BIGINT PRIMARY KEY, created_at TIMESTAMP NOT NULL);
```

<!-- generated:patterns -->
## What it matches

- a column `<name> timestamp` or `<name> timestamp without time zone`
    - `--fix` changes the type to `TIMESTAMPTZ`

<!-- /generated:patterns -->

## Why is this bad?

A `timestamp` stores a wall-clock time without its zone. Two sessions with
different `TimeZone` settings write different instants as the same value, and
`now()` stored in it loses the offset it was taken at.

## How to fix

Declare the column `TIMESTAMPTZ`, which stores an instant and shows it in each
session's zone:

```toml
[tool.sqlty.rules]
prefer-timestamptz = "warn"
```

```sql migration
-- error:
CREATE TABLE events (id BIGINT PRIMARY KEY, created_at TIMESTAMPTZ NOT NULL);
```

`sqlty breaking --fix` rewrites the type of a new `CREATE TABLE` or `ADD COLUMN`
column, precision and array kept. It leaves `ALTER COLUMN ... TYPE` alone: the
values already stored are read in the session's zone when converted, so choose the
zone with `USING col AT TIME ZONE 'UTC'`.

## Configuration

Off by default: it reports a house style, not SQL that fails or blocks, so a
team turns it on alone, or with every [schema style](../../migration-safety.md#house-style) rule:

```toml
[tool.sqlty.rules]
schema-style = "warn"
prefer-timestamptz = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing tables are never reported. `-- sqlty: ignore[prefer-timestamptz]` on the first line of a statement, or alone on its line above the statement, drops it.
