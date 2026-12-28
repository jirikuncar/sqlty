# Migrations a tool runs in a transaction

A migration tool runs a section of a file in one of three ways: statement by statement, in a
transaction of its own, or as one query, which PostgreSQL runs as a transaction. goose and
dbmate files say which by their markers; `migration-tool` says it for sqlx and golang-migrate.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
CREATE TABLE teams (id BIGINT PRIMARY KEY, name TEXT);
CREATE TYPE mood AS ENUM ('ok');
CREATE TABLE moods (mood mood);
CREATE MATERIALIZED VIEW user_emails AS SELECT id, email FROM users;
```

## A plain file is statement by statement

```sql migration
SET lock_timeout = '1s';
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
ALTER TABLE teams ADD COLUMN slug TEXT;
-- error:
ALTER TABLE users ADD COLUMN bio TEXT;
```

`missing-concurrently` inside its own `BEGIN` says where `CONCURRENTLY` works.

```sql migration
SET lock_timeout = '1s';
BEGIN;
-- error: [missing-concurrently] "create it `CONCURRENTLY`; `CONCURRENTLY` needs a migration without a transaction"
CREATE INDEX users_email ON users (email);
COMMIT;
```

## goose

### A section runs in a transaction

```sql migration
-- +goose Up
SET lock_timeout = '1s';
-- error: [concurrently-in-transaction] "PostgreSQL refuses `CONCURRENTLY` inside a transaction block, and goose runs this file in a transaction: add `-- +goose NO TRANSACTION`"
CREATE INDEX CONCURRENTLY users_email ON users (email);
-- +goose Down
DROP INDEX users_email;
```

```sql migration
-- +goose Up
SET lock_timeout = '1s';
-- error: [missing-concurrently] "create it `CONCURRENTLY`, but goose runs this file in a transaction: add `-- +goose NO TRANSACTION`"
CREATE INDEX users_email ON users (email);
-- error: [multi-table-lock] "until the migration ends: queries of any of them now wait for all of them; change one table per migration"
ALTER TABLE teams ADD COLUMN slug TEXT;
```

A concurrent refresh is accepted, and a plain one gets no such advice.

```sql migration
-- +goose Up
SET lock_timeout = '1s';
-- error:
REFRESH MATERIALIZED VIEW CONCURRENTLY user_emails;
-- error: [missing-concurrently] "needs a unique index on the view"
REFRESH MATERIALIZED VIEW user_emails;
```

### `NO TRANSACTION` runs statement by statement

```sql migration
-- +goose NO TRANSACTION
-- +goose Up
SET lock_timeout = '1s';
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
ALTER TABLE teams ADD COLUMN slug TEXT;
-- error:
ALTER TABLE users ADD COLUMN bio TEXT;
```

The line counts wherever it is.

```sql migration
-- +goose Up
SET lock_timeout = '1s';
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
-- +goose Down
-- +goose no transaction
```

### Statements goose sends together are one query

goose ends a statement at a line that ends with `;`, and sends a `StatementBegin` block whole.

```sql migration
-- +goose NO TRANSACTION
-- +goose Up
-- error: [concurrently-in-transaction] "goose sends these statements as one query, which runs as a transaction: end each with `;` at the end of its line, outside `StatementBegin`"
SET lock_timeout = '1s'; CREATE INDEX CONCURRENTLY users_email ON users (email);
-- error:
CREATE INDEX CONCURRENTLY users_team ON users (team_id); -- alone
```

```sql migration
-- +goose NO TRANSACTION
-- +goose Up
-- +goose StatementBegin
SET lock_timeout = '1s';
-- error: [concurrently-in-transaction] "goose sends these statements as one query"
CREATE INDEX CONCURRENTLY users_email ON users (email);
-- +goose StatementEnd
-- error:
CREATE INDEX CONCURRENTLY users_team ON users (team_id);
```

A transaction the file opens itself goes on past them.

```sql migration
-- +goose NO TRANSACTION
-- +goose Up
BEGIN;
SET LOCAL lock_timeout = '1s'; ALTER TABLE teams ADD COLUMN slug TEXT;
-- error: [multi-table-lock] "until `COMMIT`"
ALTER TABLE users ADD COLUMN bio TEXT;
COMMIT;
```

`BEGIN` on a line with another statement opens it too.

```sql migration
-- +goose NO TRANSACTION
-- +goose Up
BEGIN; SET LOCAL lock_timeout = '1s';
ALTER TABLE teams ADD COLUMN slug TEXT;
-- error: [multi-table-lock] "until `COMMIT`"
ALTER TABLE users ADD COLUMN bio TEXT;
-- error: [concurrently-in-transaction] "run it in a migration without one"
CREATE INDEX CONCURRENTLY users_email ON users (email);
COMMIT;
```

`COMMIT` on the line of a statement leaves that statement in the query.

```sql migration
-- +goose Up
SET lock_timeout = '1s';
-- error: [concurrently-in-transaction] "goose sends these statements as one query"
COMMIT; CREATE INDEX CONCURRENTLY users_email ON users (email);
-- error:
CREATE INDEX CONCURRENTLY users_team ON users (team_id);
```

### Replacing a primary key is one transaction

```sql migration
-- +goose Up
SET lock_timeout = '1s';
ALTER TABLE teams DROP CONSTRAINT teams_pkey;
-- error: [missing-concurrently]
ALTER TABLE teams ADD PRIMARY KEY (id);
```

### A new enum value

```sql migration
-- +goose Up
ALTER TYPE mood ADD VALUE 'meh';
-- error: [enum-value-in-transaction] "'meh' was added to `mood` in this transaction: PostgreSQL refuses a new enum value until the transaction that added it commits, so use it in the next migration"
INSERT INTO moods VALUES ('meh');
```

### `COMMIT` ends the tool's transaction, `BEGIN` inside it starts none

```sql migration
-- +goose Up
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE teams ADD COLUMN slug TEXT;
COMMIT;
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
-- error:
ALTER TABLE users ADD COLUMN bio TEXT;
```

### A check validated after the lock, and a backfill

```sql migration
-- +goose Up
SET lock_timeout = '1s';
ALTER TABLE users ADD CONSTRAINT users_email CHECK (email <> '') NOT VALID;
-- error: [constraint-scan] "until the migration ends, through the scan that validates `users_email`: `VALIDATE CONSTRAINT` in the next migration"
ALTER TABLE users VALIDATE CONSTRAINT users_email;
-- error: [unbatched-backfill]
-- error: [locked-backfill] "until the migration ends, through the whole backfill: backfill in the next migration"
UPDATE users SET email = 'x';
```

## dbmate

### A section runs in a transaction

The fix is a file of its own, not a second section: dbmate before 2.37 records the version once
per section, so PostgreSQL refuses the second one after its statements ran.

```sql migration
-- migrate:up
ALTER TYPE mood ADD VALUE 'meh';
-- error: [enum-value-in-transaction] "so use it in the next migration"
INSERT INTO moods VALUES ('meh');
-- error: [concurrently-in-transaction] "dbmate runs this section in a transaction: move the statement to a file of its own marked `-- migrate:up transaction:false`"
VACUUM users;
-- migrate:down
```

### `transaction:false` sends the section as one query

A statement alone in its section runs on its own.

```sql migration
-- migrate:up transaction:false
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email); -- alone
;
-- migrate:down
```

```sql migration
-- migrate:up transaction:false
SET lock_timeout = '1s';
-- error: [concurrently-in-transaction] "dbmate sends this section as one query, which runs as a transaction: keep the statement alone in its file"
CREATE INDEX CONCURRENTLY users_email ON users (email);
-- migrate:down
```

### Each section is run on its own

```sql migration
-- migrate:up
SET lock_timeout = '1s';
ALTER TABLE teams ADD COLUMN slug TEXT;
-- migrate:down
-- migrate:up
-- error:
ALTER TABLE users ADD COLUMN bio TEXT;
-- migrate:down
-- migrate:up transaction:false
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
-- migrate:down transaction:false
```

### A dbmate section is one query in its transaction too

```sql migration
-- migrate:up
SET lock_timeout = '1s';
COMMIT;
-- error: [concurrently-in-transaction] "dbmate runs this section in a transaction"
CREATE INDEX CONCURRENTLY users_email ON users (email);
-- migrate:down
```

## sqlx

```toml
[tool.sqlty]
migration-tool = "sqlx"
```

### A file runs in a transaction

```sql migration
SET lock_timeout = '1s';
-- error: [concurrently-in-transaction] "sqlx runs this file in a transaction: move the statement to a file of its own that starts with `-- no-transaction`"
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

### `-- no-transaction` sends the file as one query

```sql migration
-- no-transaction
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

```sql migration
-- no-transaction
SET lock_timeout = '1s';
-- error: [concurrently-in-transaction] "sqlx sends this file as one query, which runs as a transaction: keep the statement alone in its file"
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

`COMMIT` releases the locks, not the refusal.

```sql migration
-- no-transaction
SET lock_timeout = '1s';
ALTER TABLE teams ADD COLUMN slug TEXT;
COMMIT;
-- error:
ALTER TABLE users ADD COLUMN bio TEXT;
-- error: [concurrently-in-transaction]
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

The file is one query inside sqlx's transaction too, so `COMMIT` does not help there.

```sql migration
SET lock_timeout = '1s';
COMMIT;
-- error: [concurrently-in-transaction] "sqlx runs this file in a transaction"
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

The marker counts only at the start of the file.

```sql migration
SET lock_timeout = '1s';
-- no-transaction
-- error: [concurrently-in-transaction] "sqlx runs this file in a transaction"
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

### goose and dbmate markers decide over the key

```sql migration
-- +goose NO TRANSACTION
-- +goose Up
SET lock_timeout = '1s';
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

## golang-migrate

```toml
[tool.sqlty]
migration-tool = "golang-migrate"
```

```sql migration
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
```

```sql migration
SET lock_timeout = '1s';
ALTER TABLE teams ADD COLUMN slug TEXT;
-- error: [multi-table-lock] "until the migration ends"
ALTER TABLE users ADD COLUMN bio TEXT;
-- error: [concurrently-in-transaction] "golang-migrate sends this file as one query, which runs as a transaction: keep the statement alone in its file"
CREATE INDEX CONCURRENTLY users_email ON users (email);
```
