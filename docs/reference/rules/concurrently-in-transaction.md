---
order: 442
group: "migration"
severity: "error"
fixable: false
summary: "Migration runs CONCURRENTLY or VACUUM inside a transaction block"
origin: "Migration"
---

# concurrently-in-transaction

Default severity: **error**

## What it does

Reports a new statement that runs `CONCURRENTLY`, a `VACUUM` or a `REPACK` of every
table inside a transaction: between `BEGIN` (or `START TRANSACTION`) and `COMMIT` in the
same migration file, or in the transaction a
[migration tool](../../guide/breaking-changes.md#migrations-a-tool-runs-in-a-transaction)
runs the file in. `REFRESH MATERIALIZED VIEW CONCURRENTLY` works there.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT);
```

```sql migration
BEGIN;
-- error: [concurrently-in-transaction] "PostgreSQL refuses `CONCURRENTLY` inside a transaction block: run it in a migration without one"
CREATE INDEX CONCURRENTLY users_email ON users (email);
COMMIT;
```

```sql migration
BEGIN;
-- error: [concurrently-in-transaction] "PostgreSQL refuses `VACUUM` inside a transaction block: run it in a migration without one"
VACUUM (ANALYZE) users;
COMMIT;
```

```sql migration
BEGIN;
SET LOCAL lock_timeout = '2s';
-- error: [concurrently-in-transaction] "PostgreSQL refuses `REPACK (CONCURRENTLY)` inside a transaction block: run it in a migration without one"
REPACK (CONCURRENTLY) users;
COMMIT;
```

<!-- generated:patterns -->
## What it matches

Of those that fit the same part of the SQL, the first is reported:

- `CREATE INDEX CONCURRENTLY ...`, `CREATE UNIQUE INDEX CONCURRENTLY ...` or `DROP INDEX CONCURRENTLY ...`
    - a transaction block is open
- `REINDEX ...` or `ALTER TABLE <table> DETACH PARTITION <partition> ...`
    - a transaction block is open
    - `...` contains `CONCURRENTLY`
- `VACUUM ...`
    - a transaction block is open
- `REPACK ...`
    - a transaction block is open
    - `...` contains `CONCURRENTLY`
- `REPACK ...`
    - a transaction block is open
    - the command names no table

<!-- /generated:patterns -->

## Why is this bad?

PostgreSQL refuses `CREATE INDEX CONCURRENTLY`, `DROP INDEX CONCURRENTLY`,
`REINDEX CONCURRENTLY`, `DETACH PARTITION ... CONCURRENTLY`,
`REPACK (CONCURRENTLY)`, `REPACK` of every table and
[`VACUUM`](https://www.postgresql.org/docs/current/sql-vacuum.html) inside a
transaction block, so the migration fails.

## How to fix

Run the statement outside the transaction; for goose, dbmate, sqlx and golang-migrate the
message says how. Alembic's `--sql` output marks
`autocommit_block()` with `COMMIT` before and `BEGIN` after it; Django needs
`atomic = False` on the migration.

## Configuration

An error by default: the migration fails at this statement. Lower or turn it off:

```toml
[tool.sqlty.rules]
concurrently-in-transaction = "warn"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have. A table created earlier in the migrations is new and empty, so it is not
reported until rows are copied into it. `-- sqlty: ignore[concurrently-in-transaction]` on the first line of a statement, or alone on its line above the statement, drops it.
