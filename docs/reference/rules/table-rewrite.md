---
order: 444
group: "migration"
severity: "warn"
fixable: false
summary: "Migration rewrites a table under an ACCESS EXCLUSIVE lock"
origin: "Migration"
---

# table-rewrite

Default severity: **warn**

## What it does

Reports a new statement that rewrites a table that already has rows:
`ADD COLUMN` with a default that calls a volatile function (a PostgreSQL built-in such as
`gen_random_uuid()`, `random()` or `clock_timestamp()`, a `uuid-ossp` or `pgcrypto` generator,
or a function the migrations create without `IMMUTABLE` or `STABLE`; one SQLTy cannot classify is
[`unknown-default-volatility`](unknown-default-volatility.md)), a `serial` type, an identity column or a
stored generated column; `ALTER COLUMN ... TYPE` to a type that needs a rewrite,
or with a `USING` expression that computes a new value;
`SET LOGGED`, `SET UNLOGGED` and `SET TABLESPACE`; `VACUUM FULL`, `CLUSTER` and
PostgreSQL 19's `REPACK` without `CONCURRENTLY`.

`against.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, email VARCHAR(100), score NUMERIC(5, 2), n INTEGER);
```

```sql migration
SET lock_timeout = '2s';
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while adding `token` rewrites it: its default calls gen_random_uuid(), which is volatile, so each row gets its own value"
ALTER TABLE users ADD COLUMN token UUID DEFAULT gen_random_uuid();
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while changing `id` to BIGINT rewrites it and its indexes"
ALTER TABLE users ALTER COLUMN id TYPE BIGINT;
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while `VACUUM FULL` rewrites it"
VACUUM FULL users;
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while `REPACK` rewrites it: rebuild it online with `REPACK (CONCURRENTLY)`, outside a transaction block"
REPACK users;
```

A constant or stable default (`now()`) is stored once, not per row, and a type
change PostgreSQL can make without touching the rows is not reported: a longer
or unbounded `varchar`, `varchar` to `text`, `numeric` with more precision and
the same scale, or `cidr` to `inet`:

```sql migration
SET lock_timeout = '2s';
-- error:
ALTER TABLE users ADD COLUMN created_at TIMESTAMPTZ NOT NULL DEFAULT now();
ALTER TABLE users ALTER COLUMN email TYPE TEXT;
ALTER TABLE users ALTER COLUMN score TYPE NUMERIC(9, 2);
```

A `USING` expression that computes a new value rewrites the table even when the
type stays, while one that only reads the column, bare, parenthesised or cast to
the new type, is judged by the type change alone:

```sql migration
SET lock_timeout = '2s';
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while `USING n + 1` on `n` rewrites it and its indexes"
ALTER TABLE users ALTER COLUMN n TYPE INTEGER USING n + 1;
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while `USING upper(email)` on `email` rewrites it"
ALTER TABLE users ALTER COLUMN email TYPE VARCHAR(200) USING upper(email);
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while `USING id` on `n` rewrites it"
ALTER TABLE users ALTER COLUMN n TYPE INTEGER USING id;
```

```sql migration
SET lock_timeout = '2s';
-- error:
ALTER TABLE users ALTER COLUMN n TYPE INTEGER USING n;
ALTER TABLE users ALTER COLUMN n TYPE INTEGER USING (n);
ALTER TABLE users ALTER COLUMN n TYPE INTEGER USING n::INTEGER;
ALTER TABLE users ALTER COLUMN n TYPE INT USING CAST(users.n AS INT4);
ALTER TABLE users ALTER COLUMN email TYPE TEXT USING email::TEXT;
```

<!-- generated:patterns -->
## What it matches

Of those that fit the same part of the SQL, the first is reported:

- `VACUUM ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
- `CLUSTER ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
- `REPACK ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - `...` does not contain `CONCURRENTLY`
- `ALTER TABLE <table> SET TABLESPACE ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
- `ALTER TABLE <table> SET <logged>`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - `<logged>` is `LOGGED` or `UNLOGGED`
- `ALTER TABLE <table> ALTER COLUMN <column> TYPE <new> ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - `<new>` is a type stored as the old one, with a `USING` that changes the values
- `ALTER TABLE <table> ALTER COLUMN <column> TYPE <new> ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - `<new>` is a type stored differently from the old one, or whose old one SQLTy does not know
- `ALTER TABLE <table> ADD COLUMN <column> <type> ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - `<type>` is `smallserial`, `serial2`, `serial`, `serial4`, `bigserial` or `serial8`
- `ALTER TABLE <table> ADD COLUMN <column> <type> ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - `...` contains `AS IDENTITY`
- `ALTER TABLE <table> ADD COLUMN <column> <type> ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - `...` contains `AS STORED`
- `ALTER TABLE <table> ADD COLUMN <column> <type> ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - the default calls a volatile function

<!-- /generated:patterns -->

## Why is this bad?

A rewrite copies every row to new storage, and rebuilds the indexes, while it
holds `ACCESS EXCLUSIVE`: no query of the table runs until it is done.

## How to fix

Add the column without the default, backfill it in batches, then set the
default. To change a type, add a new column, write both, backfill, and switch
reads over. Rebuild a bloated table online with `REPACK (CONCURRENTLY)` on PostgreSQL 19,
or `pg_repack` or `pg_squeeze` before it, outside migrations.

## Configuration

An error by default: the table can't be read or written until every row is copied. Lower or turn it off:

```toml
[tool.sqlty.rules]
table-rewrite = "warn"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have. A table created earlier in the migrations is new and empty, so it is not
reported until rows are copied into it. `-- sqlty: ignore[table-rewrite]` on the first line of a statement, or alone on its line above the statement, drops it.
