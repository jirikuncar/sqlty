---
order: 458
group: "migration"
severity: "warn"
fixable: false
summary: "Migration adds a column whose default may rewrite the table"
origin: "Migration"
---

# unknown-default-volatility

Default severity: **warn**

## What it does

Reports a new `ADD COLUMN` on a table that has rows whose default calls a function SQLTy cannot
classify as volatile or not: one that is neither a PostgreSQL built-in, nor a `uuid-ossp` or
`pgcrypto` function, nor created by an earlier statement of the migrations, or an SQL-language
function not declared `IMMUTABLE` or `STABLE`. A default that calls a volatile function is
[`table-rewrite`](table-rewrite.md) instead.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY);
CREATE FUNCTION fixed_code() RETURNS TEXT LANGUAGE plpgsql IMMUTABLE AS $$ BEGIN RETURN 'x'; END $$;
```

```sql migration
SET lock_timeout = '2s';
-- error: [unknown-default-volatility] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while adding `code` may rewrite it: its default calls make_code(), which SQLTy cannot classify"
ALTER TABLE users ADD COLUMN code TEXT DEFAULT make_code();
```

```sql migration
SET lock_timeout = '2s';
-- error:
ALTER TABLE users ADD COLUMN code TEXT DEFAULT fixed_code();
ALTER TABLE users ADD COLUMN created_at TIMESTAMPTZ DEFAULT now();
```

<!-- generated:patterns -->
## What it matches

- `ALTER TABLE <table> ADD COLUMN <column> <type> ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - the default calls a function whose volatility SQLTy does not know
    - `<type>` is not `smallserial`, `serial2`, `serial`, `serial4`, `bigserial` or `serial8`
    - `...` does not contain `AS IDENTITY` or `AS STORED`

<!-- /generated:patterns -->

## Why is this bad?

PostgreSQL stores a non-volatile default once, but computes a volatile one for every existing
row, rewriting the table under `ACCESS EXCLUSIVE`: no query of the table runs until it is done.
A function created without a volatility is `VOLATILE`.

## How to fix

Create the function in a migration with the volatility it has (`IMMUTABLE` or `STABLE`), so
SQLTy can tell. Otherwise add the column without the default, backfill it in batches, then
set the default.

## Configuration

A warning by default: the function may well be stable. Turn it off when the migrations do not
create the functions defaults call, as with functions a platform provides:

```toml
[tool.sqlty.rules]
unknown-default-volatility = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[`migrations`](../../reference/configuration.md#migrations) files that the `--against`
baseline does not have. `-- sqlty: ignore[unknown-default-volatility]` on the first line of a
statement, or alone on its line above the statement, drops it.
