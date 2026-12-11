# Migrations a tool runs in a transaction

Flyway, goose, dbmate and sqlx run each migration file in a transaction of their own.
`migrations-in-transaction = true` judges every file as if it began with `BEGIN` and ended
with `COMMIT`, unless the file opts out the way its tool reads.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
CREATE TABLE teams (id BIGINT PRIMARY KEY, name TEXT);
CREATE TYPE mood AS ENUM ('ok');
CREATE TABLE moods (mood mood);
```

## Without the setting a file is not a transaction

```sql migration
SET lock_timeout = '1s';
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
ALTER TABLE teams ADD COLUMN slug TEXT;
-- error:
ALTER TABLE users ADD COLUMN bio TEXT;
```

## With the setting

```toml
migrations-in-transaction = true
```

### `CONCURRENTLY` fails

```sql migration
SET lock_timeout = '1s';
-- error: [concurrently-in-transaction] "PostgreSQL refuses `CONCURRENTLY` inside a transaction block, and `migrations-in-transaction` runs this file in one: run it in a migration your tool runs without a transaction"
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

### An index built without `CONCURRENTLY` says where to build it

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "`CREATE INDEX` blocks writes to `users` until the index is built: create it `CONCURRENTLY`; `CONCURRENTLY` needs a migration without a transaction"
CREATE INDEX users_email ON users (email);
```

### Locks add up to the end of the file

```sql migration
SET lock_timeout = '1s';
ALTER TABLE teams ADD COLUMN slug TEXT;
-- error: [multi-table-lock] "locks `users` while this transaction still holds `teams`: queries of any of them now wait for all of them, until the migration ends; change one table per migration"
ALTER TABLE users ADD COLUMN bio TEXT;
```

### Validating after the lock

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users ADD CONSTRAINT users_email CHECK (email <> '') NOT VALID;
-- error: [constraint-scan] "validating `users_email` in the transaction that locked `users` holds that lock through the scan: `VALIDATE CONSTRAINT` in the next migration"
ALTER TABLE users VALIDATE CONSTRAINT users_email;
```

### A backfill after the lock

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users ADD COLUMN handle TEXT;
-- error: [unbatched-backfill]
-- error: [locked-backfill] "an earlier statement of this transaction locks `users` against writes, so they wait for the whole backfill: backfill in the next migration"
UPDATE users SET handle = email;
```

### A new enum value

```sql migration
-- error:
ALTER TYPE mood ADD VALUE 'meh';
-- error: [enum-value-in-transaction] "'meh' was added to `mood` in this transaction: PostgreSQL refuses a new enum value until the transaction that added it commits, so use it in the next migration"
INSERT INTO moods VALUES ('meh');
```

### `COMMIT` ends the transaction, `BEGIN` inside it starts none

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE teams ADD COLUMN slug TEXT;
-- error: [multi-table-lock] "until the migration ends; change one table per migration"
ALTER TABLE users ADD COLUMN bio TEXT;
COMMIT;
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
BEGIN;
ALTER TABLE users ADD CONSTRAINT users_email CHECK (email <> '') NOT VALID;
-- error: [constraint-scan] "`COMMIT` before `VALIDATE CONSTRAINT`"
ALTER TABLE users VALIDATE CONSTRAINT users_email;
COMMIT;
```

### A file whose tool runs it without a transaction

sqlx reads `-- no-transaction` as the first line, goose a `-- +goose NO TRANSACTION` line,
and dbmate `transaction:false` on the `-- migrate:up` line.

```sql migration
-- no-transaction
SET lock_timeout = '1s';
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

```sql migration
-- +goose NO TRANSACTION
-- +goose Up
SET lock_timeout = '1s';
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

```sql migration
-- migrate:up transaction:false
SET lock_timeout = '1s';
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

### A marker that is not the tool's

```sql migration
SET lock_timeout = '1s';
-- no-transaction
-- error: [concurrently-in-transaction]
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

```sql migration
-- migrate:up
SET lock_timeout = '1s';
-- error: [concurrently-in-transaction]
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

## A file in an explicit transaction

Without the setting, `missing-concurrently` inside `BEGIN` and `COMMIT` says the same.

```sql migration
SET lock_timeout = '1s';
BEGIN;
-- error: [missing-concurrently] "create it `CONCURRENTLY`; `CONCURRENTLY` needs a migration without a transaction"
CREATE INDEX users_email ON users (email);
COMMIT;
```
