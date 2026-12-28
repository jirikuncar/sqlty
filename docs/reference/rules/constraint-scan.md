---
order: 443
group: "migration"
severity: "warn"
fixable: true
summary: "Migration checks every row of a table while it holds its lock"
origin: "Migration"
---

# constraint-scan

Default severity: **warn**

## What it does

Reports a new statement that makes PostgreSQL check every existing row while it
holds a lock that blocks writes: a `FOREIGN KEY` or `CHECK` constraint added
without `NOT VALID`, an `EXCLUDE` constraint, which has no `NOT VALID`,
`SET NOT NULL` on a column without a validated `CHECK (column IS NOT NULL)`,
`ATTACH PARTITION` of a table without a validated `CHECK` on the partition key
(more than `IS NOT NULL`) and a `NOT NULL` key, always for a hash or expression
key, and a new partition of a table whose default partition has no such `CHECK`,
which PostgreSQL scans for rows of the new one. It also reports `VALIDATE
CONSTRAINT` in a transaction that already locked the table against writes, such
as the one that added the constraint.

`against.sql`:

```sql
CREATE TABLE teams (id BIGINT PRIMARY KEY);
CREATE TABLE users (id BIGINT PRIMARY KEY, team_id BIGINT, bio TEXT);
```

```sql migration
SET lock_timeout = '2s';
-- error: [constraint-scan] "SHARE ROW EXCLUSIVE lock on `users` and `teams` blocks writes while the constraint checks every row of `users`: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it"
ALTER TABLE users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES teams (id);
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while `SET NOT NULL` scans it for NULLs"
ALTER TABLE users ALTER COLUMN bio SET NOT NULL;
```

Added `NOT VALID` and validated in a later statement, neither blocks writes
while rows are checked; PostgreSQL 12 and later use the validated check for
`SET NOT NULL`:

```sql migration
SET lock_timeout = '2s';
-- error:
ALTER TABLE users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES teams (id) NOT VALID;
ALTER TABLE users VALIDATE CONSTRAINT users_team;
ALTER TABLE users ADD CONSTRAINT users_bio CHECK (bio IS NOT NULL) NOT VALID;
ALTER TABLE users VALIDATE CONSTRAINT users_bio;
ALTER TABLE users ALTER COLUMN bio SET NOT NULL;
```

In one transaction, the lock `ADD CONSTRAINT` takes is held until `COMMIT`,
through the whole validation:

```sql migration
SET lock_timeout = '2s';
BEGIN;
ALTER TABLE users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES teams (id) NOT VALID;
-- error: [constraint-scan] "SHARE ROW EXCLUSIVE lock on `users` and `teams` blocks writes until `COMMIT`, through the scan that validates `users_team`: `COMMIT` before `VALIDATE CONSTRAINT`"
ALTER TABLE users VALIDATE CONSTRAINT users_team;
COMMIT;
```

<!-- generated:patterns -->
## What it matches

Of those that fit the same part of the SQL, the first is reported:

- `ALTER TABLE <table> ADD CHECK ...` or `ALTER TABLE <table> ADD FOREIGN KEY ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - `...` does not contain `NOT VALID`
- `ALTER TABLE <table> ADD EXCLUDE ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
- `ALTER TABLE <table> ALTER COLUMN <column> SET NOT NULL`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - `<column>` is a column without a validated `CHECK (column IS NOT NULL)`
- `ALTER TABLE <table> ATTACH PARTITION <partition> ...`
    - the table can hold rows, and the statement takes a lock on it that blocks writes
    - `<partition>` is a table that can hold rows and has no validated `CHECK` of the bounds with a `NOT NULL` key
- a new partition `OF <table> DEFAULT <default>`
    - `<default>` is a default partition that can hold rows and has no validated `CHECK` on the partition key
- `ALTER TABLE <table> VALIDATE CONSTRAINT <constraint>`
    - the transaction already holds a lock on the table that blocks writes
    - a migration tool opened the transaction
- `ALTER TABLE <table> VALIDATE CONSTRAINT <constraint>`
    - the transaction already holds a lock on the table that blocks writes

<!-- /generated:patterns -->

## Why is this bad?

A validated foreign key locks both tables against writes while every row is
checked; a `CHECK` constraint and `SET NOT NULL` hold `ACCESS EXCLUSIVE`, which
blocks reads too. `VALIDATE CONSTRAINT` checks the rows under `SHARE UPDATE
EXCLUSIVE`, which lets reads and writes go on.

## How to fix

Add the constraint `NOT VALID`, then `VALIDATE CONSTRAINT` it as a separate
statement, after the transaction that added it commits. For `SET NOT NULL`, validate a `CHECK (column IS NOT NULL)` first;
before `ATTACH PARTITION`, make the key `NOT NULL` and validate a `CHECK` that
matches the partition bounds;
drop it afterwards if you like.

Outside a transaction, `sqlty breaking --fix` writes both statements for a named `CHECK` or
foreign key.

## Configuration

An error by default: writes stop while the whole table is read. Lower or turn it off:

```toml
[tool.sqlty.rules]
constraint-scan = "warn"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have. A table created earlier in the migrations is new and empty, so it is not
reported until rows are copied into it. `-- sqlty: ignore[constraint-scan]` on the first line of a statement, or alone on its line above the statement, drops it.
