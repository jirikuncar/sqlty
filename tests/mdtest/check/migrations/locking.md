# Locks, timeouts and index builds

`missing-concurrently`, `missing-lock-timeout`, `table-rewrite`, `concurrently-in-transaction` and `multi-table-lock` report a migration statement that blocks writes on a table the database already has; a table the migration creates, and a lock that lets writes go on, are not reported.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
```

## A column with an inline unique constraint

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while the constraint builds its index"
-- error: [add-required-column]
ALTER TABLE users ADD COLUMN handle TEXT PRIMARY KEY;
```

## A table the baseline has is not new

```sql migration
SET lock_timeout = '1s';
CREATE TABLE IF NOT EXISTS users (id BIGINT);
-- error: [missing-concurrently]
CREATE INDEX users_email ON users (email);
```

## The baseline in another case

```sql migration
-- error:
create table users (id bigint primary key, email text, team_id bigint);
```

## A pg_dump header is judged like any migration

A dump belongs in `schema`, which is never judged.

```sql migration
--
-- PostgreSQL database dump
--

SET lock_timeout = '1s';
-- error: [missing-concurrently]
CREATE INDEX users_email ON public.users USING btree (email);
```

## A table copied with `LIKE` is new

```sql migration
-- error:
CREATE TABLE users_archive (LIKE users INCLUDING DEFAULTS INCLUDING CONSTRAINTS);
CREATE INDEX users_archive_email ON users_archive (email);
```

## Rows copied into a new table

```sql migration
SET lock_timeout = '1s';
CREATE TABLE users_archive (LIKE users INCLUDING ALL);
INSERT INTO users_archive SELECT * FROM users;
-- error: [missing-concurrently] "SHARE lock on `users_archive` blocks writes"
CREATE INDEX users_archive_email ON users_archive (email);
```

## An ignore comment on the line above

```sql migration
SET lock_timeout = '1s';
-- sqlty: ignore[missing-concurrently]
-- error:
CREATE INDEX users_email ON users (email);
```

A blank line between the comment and the statement ends it.

```sql migration
SET lock_timeout = '1s';
-- sqlty: ignore[missing-concurrently]
/* built before the backfill */
-- error:
CREATE INDEX users_email
    ON users (email);
```

```sql migration
SET lock_timeout = '1s';
-- sqlty: ignore[missing-concurrently]

-- error: [missing-concurrently]
CREATE INDEX users_email ON users (email);
```

## A lock timeout set for one transaction

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
ALTER TABLE users ADD COLUMN bio TEXT;
COMMIT;
-- error: [missing-lock-timeout]
ALTER TABLE users ADD COLUMN about TEXT;
```

## A lock timeout above the maximum

```toml
[tool.sqlty.rules.missing-lock-timeout]
max = "2s"
```

```sql migration
SET lock_timeout TO 2000;
-- error:
ALTER TABLE users ADD COLUMN bio TEXT;
```

```sql migration
SET lock_timeout = '1min';
-- error: [missing-lock-timeout] "with `lock_timeout` 1min, above the configured maximum of 2s"
ALTER TABLE users ADD COLUMN bio TEXT;
```

The `SET LOCAL` of a transaction wins over the session's, until the transaction ends.

```sql migration
SET lock_timeout = '1s';
BEGIN;
SET LOCAL lock_timeout = '10s';
-- error: [missing-lock-timeout] "with `lock_timeout` 10s"
ALTER TABLE users ADD COLUMN bio TEXT;
COMMIT;
```

```sql migration
SET lock_timeout = '10s';
BEGIN;
SET LOCAL lock_timeout = '500ms';
ALTER TABLE users ADD COLUMN bio TEXT;
COMMIT;
-- error: [missing-lock-timeout] "with `lock_timeout` 10s"
ALTER TABLE users ADD COLUMN about TEXT;
```

A later session `SET` replaces the `SET LOCAL`, as in PostgreSQL.

```sql migration
BEGIN;
SET LOCAL lock_timeout = '500ms';
SET lock_timeout = '1min';
-- error: [missing-lock-timeout] "with `lock_timeout` 1min"
ALTER TABLE users ADD COLUMN bio TEXT;
COMMIT;
```

A value that PostgreSQL reads as zero turns the timeout off.

```sql migration
SET lock_timeout = '0.0s';
-- error: [missing-lock-timeout] "without `SET lock_timeout` first"
ALTER TABLE users ADD COLUMN bio TEXT;
```

A value sqlty cannot read, such as a template variable, counts as within the maximum.

```sql migration
SET lock_timeout = '${timeout}';
-- error:
ALTER TABLE users ADD COLUMN bio TEXT;
```

### A severity in the table

```toml
[tool.sqlty.rules.missing-lock-timeout]
severity = "ignore"
```

```sql migration
SET lock_timeout = '1min';
-- error:
ALTER TABLE users ADD COLUMN bio TEXT;
```

## A generated column rewrites the table only when stored

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "a stored generated column is computed for every existing row"
ALTER TABLE users ADD COLUMN id2 BIGINT GENERATED ALWAYS AS (id * 2) STORED;
ALTER TABLE users ADD COLUMN id3 BIGINT GENERATED ALWAYS AS (id * 3) VIRTUAL;
ALTER TABLE users ADD COLUMN id4 BIGINT GENERATED ALWAYS AS (id * 4);
```

## Vacuuming in and out of a transaction

```sql migration
SET lock_timeout = '1s';
-- error:
VACUUM ANALYZE users;
BEGIN;
-- error: [concurrently-in-transaction] "PostgreSQL refuses `VACUUM` inside a transaction block"
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while `VACUUM FULL` rewrites it"
VACUUM (FULL, VERBOSE) users;
COMMIT;
```

## An index build waits for its lock

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
CREATE MATERIALIZED VIEW user_emails AS SELECT email FROM users;
```

```sql migration
-- error: [missing-concurrently]
-- error: [missing-lock-timeout]
CREATE INDEX users_email ON users (email);
```

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently]
CREATE INDEX users_email ON users (email);
```

```sql migration
-- error: [missing-concurrently]
-- error: [missing-lock-timeout]
REINDEX TABLE users;
```

```sql migration
-- error: [missing-concurrently]
-- error: [missing-lock-timeout]
REFRESH MATERIALIZED VIEW user_emails;
```

```sql migration
-- error: [table-rewrite]
-- error: [missing-lock-timeout]
VACUUM FULL users;
```

```sql migration
-- error: [table-rewrite]
-- error: [missing-lock-timeout]
CLUSTER users;
```

```sql migration
-- error: [table-rewrite]
-- error: [missing-lock-timeout]
VACUUM (FULL, ANALYZE) users;
```

An index build sqlparser does not read, with a tablespace or `ON ONLY`, waits too:

```sql migration
-- error: [missing-concurrently]
-- error: [missing-lock-timeout]
CREATE INDEX users_email ON users (email) TABLESPACE fast;
```

An option turned off with `false` or `'off'` is off:

```sql migration
-- error: [missing-concurrently]
-- error: [missing-lock-timeout]
REINDEX (CONCURRENTLY false) TABLE users;
VACUUM (FULL 'off') users;
```

One file reports the timeout once:

```sql migration
-- error: [missing-concurrently]
-- error: [missing-lock-timeout]
CREATE INDEX users_email ON users (email);
-- error: [table-rewrite]
CLUSTER users;
```

The concurrent forms and the tables the migration created wait for nothing:

```sql migration
-- error:
CREATE INDEX CONCURRENTLY users_email ON users (email);
REINDEX TABLE CONCURRENTLY users;
REFRESH MATERIALIZED VIEW CONCURRENTLY user_emails;
CREATE TABLE t (id INT);
CREATE INDEX t_id ON t (id);
CLUSTER t;
VACUUM FULL t;
REINDEX TABLE t;
CREATE INDEX t_id_2 ON t (id);
REINDEX (VERBOSE) INDEX t_id_2;
CLUSTER (VERBOSE) t;
CLUSTER t_id ON t;
VACUUM (FULL, ANALYZE) t;
CREATE TABLE teams (id BIGINT PRIMARY KEY);
REINDEX INDEX teams_pkey;
```

## A concurrent refresh inside a transaction block

PostgreSQL accepts `REFRESH MATERIALIZED VIEW CONCURRENTLY` inside a transaction block, unlike
`CONCURRENTLY` of an index.

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
REFRESH MATERIALIZED VIEW CONCURRENTLY user_emails;
-- error: [concurrently-in-transaction] "PostgreSQL refuses `CONCURRENTLY` inside a transaction block"
DROP INDEX CONCURRENTLY users_pkey;
COMMIT;
```

## REPACK

PostgreSQL 19's `REPACK` rewrites the table under an ACCESS EXCLUSIVE lock like `VACUUM FULL`
and `CLUSTER`; `REPACK (CONCURRENTLY)` takes that lock only to swap the files at the end, so
it still needs a lock timeout, and runs only outside a transaction block, as does `REPACK` of
every table.

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "rebuild it online with `REPACK (CONCURRENTLY)`"
REPACK users USING INDEX users_pkey;
REPACK (CONCURRENTLY) users;
CREATE TABLE t (id INT);
REPACK (VERBOSE) t;
BEGIN;
-- error: [table-rewrite] "rebuild it online with `REPACK (CONCURRENTLY)`"
REPACK users;
-- error: [concurrently-in-transaction] "PostgreSQL refuses `REPACK (CONCURRENTLY)` inside a transaction block"
REPACK (CONCURRENTLY) users;
-- error: [concurrently-in-transaction] "PostgreSQL refuses `REPACK` inside a transaction block"
-- error: [table-rewrite] "rebuild them online with `REPACK (CONCURRENTLY)`"
REPACK;
COMMIT;
```

```sql migration
-- error: [missing-lock-timeout] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes, and without `SET lock_timeout` first"
REPACK (CONCURRENTLY) users;
```

## Reindexing a table the migration creates

```sql migration
SET lock_timeout = '1s';
CREATE TABLE drafts (id BIGINT PRIMARY KEY);
-- error:
REINDEX TABLE drafts;
```

## An index rebuild holds its lock until the transaction ends

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
-- error: [missing-concurrently]
REINDEX INDEX users_pkey;
-- error: [locked-backfill] "ACCESS EXCLUSIVE lock on `users_pkey` blocks reads and writes of `users` until `COMMIT`, through the whole backfill"
UPDATE users SET email = '' WHERE id BETWEEN 1 AND 9;
COMMIT;
```

## Indexes of keys a pg_dump schema adds

`against.sql`:

```sql
CREATE TABLE teams (id BIGINT, name TEXT);
ALTER TABLE ONLY teams ADD CONSTRAINT teams_pkey PRIMARY KEY (id);
CREATE TABLE events (id INT, at DATE) PARTITION BY RANGE (at);
```

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
-- error: [missing-concurrently]
REINDEX INDEX teams_pkey;
-- error: [locked-backfill] "ACCESS EXCLUSIVE lock on `teams_pkey` blocks reads and writes of `teams` until `COMMIT`, through the whole backfill"
UPDATE teams SET name = '' WHERE id BETWEEN 1 AND 9;
COMMIT;
```

An index of a partitioned table can't be built `CONCURRENTLY`:

```sql migration
SET lock_timeout = '1s';
-- error:
CREATE INDEX events_at ON ONLY events (at);
```

## Dropping an index locks its table

`against.sql`:

```sql
CREATE TABLE teams (id BIGINT PRIMARY KEY);
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT);
CREATE INDEX users_email ON users (email);
```

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE teams ADD COLUMN name TEXT;
-- error: [missing-concurrently]
-- error: [multi-table-lock] "ACCESS EXCLUSIVE lock on `teams` and `users` blocks reads and writes until `COMMIT`"
DROP INDEX users_email;
COMMIT;
```

## Locks that let writes go on

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
-- error:
LOCK TABLE users IN ACCESS SHARE MODE;
ALTER TABLE events SET (fillfactor = 70);
CREATE TEMP TABLE ids (id BIGINT);
INSERT INTO ids SELECT id FROM users;
UPDATE ids SET id = id + 1;
COMMIT;
```

## A statement that needs two tables at once

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
-- error:
LOCK TABLE users, events;
COMMIT;
```

## Dropping a foreign key locks the table it references

`against.sql`:

```sql
CREATE TABLE teams (id BIGINT PRIMARY KEY);
CREATE TABLE users (id BIGINT PRIMARY KEY, team_id BIGINT REFERENCES teams (id));
```

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE teams ADD COLUMN name TEXT;
-- error: [multi-table-lock] "ACCESS EXCLUSIVE lock on `teams` and `users` blocks reads and writes until `COMMIT`"
ALTER TABLE users DROP COLUMN team_id;
COMMIT;
BEGIN;
ALTER TABLE users ADD COLUMN team BIGINT;
-- error:
ALTER TABLE users DROP CONSTRAINT users_team_id_fkey;
COMMIT;
```

### Not once the foreign key is gone

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users RENAME TO members;
ALTER TABLE members DROP CONSTRAINT users_team_id_fkey;
BEGIN;
ALTER TABLE teams ADD COLUMN name TEXT;
-- error: [truncate-cascade]
TRUNCATE teams CASCADE;
COMMIT;
```

## TRUNCATE CASCADE of a table no foreign key references

```sql migration
SET lock_timeout = '1s';
-- error:
TRUNCATE users CASCADE;
```
