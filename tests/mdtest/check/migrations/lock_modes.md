# Lock modes

A migration diagnostic about a lock starts with the PostgreSQL lock mode, the relations it is taken on and what it blocks, summarized from the [conflict table](https://www.postgresql.org/docs/17/explicit-locking.html#LOCKING-TABLES).

`against.sql`:

```sql
CREATE TABLE teams (id BIGINT PRIMARY KEY, name TEXT);
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
CREATE INDEX users_email ON users (email);
CREATE MATERIALIZED VIEW team_sizes AS SELECT team_id, count(*) AS n FROM users GROUP BY team_id;
CREATE TABLE events (id BIGINT, at DATE) PARTITION BY RANGE (at);
CREATE TABLE events_rest PARTITION OF events DEFAULT;
CREATE TABLE events_09 (id BIGINT, at DATE);
```

## SHARE

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "SHARE lock on `users` blocks writes until the index is built"
CREATE INDEX users_team ON users (team_id);
```

## SHARE ROW EXCLUSIVE on both tables of a foreign key

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "SHARE ROW EXCLUSIVE lock on `users` and `teams` blocks writes while the constraint checks every row of `users`"
ALTER TABLE users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES teams (id);
```

## EXCLUSIVE

```sql migration
-- error: [missing-lock-timeout] "EXCLUSIVE lock on `users` blocks writes and `SELECT ... FOR UPDATE/SHARE`, and without `SET lock_timeout` first"
LOCK TABLE users IN EXCLUSIVE MODE;
```

## ACCESS EXCLUSIVE

A `CHECK` constraint blocks reads too, unlike a foreign key.

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while the constraint checks every row of `users`"
ALTER TABLE users ADD CONSTRAINT users_email_set CHECK (email <> '');
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while `SET NOT NULL` scans it for NULLs"
ALTER TABLE users ALTER COLUMN email SET NOT NULL;
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while changing `team_id` to TEXT rewrites it"
ALTER TABLE users ALTER COLUMN team_id TYPE TEXT;
-- error: [missing-concurrently] "ACCESS EXCLUSIVE lock on `team_sizes` blocks reads and writes"
REFRESH MATERIALIZED VIEW team_sizes;
```

```sql migration
-- error: [missing-lock-timeout] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes, and without `SET lock_timeout` first"
LOCK TABLE users;
```

`DROP INDEX` locks the index's table.

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes, and while `DROP INDEX` waits for it"
DROP INDEX users_email;
```

## REINDEX

`REINDEX` locks the table SHARE and the index ACCESS EXCLUSIVE; the planner locks every index of a table it plans a query on, so it blocks reads of the table too.

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "ACCESS EXCLUSIVE lock on `users_email` blocks reads and writes of `users`"
REINDEX INDEX users_email;
-- error: [missing-concurrently] "ACCESS EXCLUSIVE lock on the indexes of `users` blocks reads and writes"
REINDEX TABLE users;
```

## A whole database

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on every table blocks reads and writes while `VACUUM FULL` rewrites it"
VACUUM FULL;
```

## Partitions

Attaching locks the parent SHARE UPDATE EXCLUSIVE, which blocks no query, so only the partitions it scans are named.

```sql migration
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `events_09` blocks reads and writes while `ATTACH PARTITION` scans it"
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `events_rest` blocks reads and writes while a new partition of `events` scans it"
-- error: [missing-lock-timeout] "ACCESS EXCLUSIVE lock on `events_09` and `events_rest` blocks reads and writes, and without `SET lock_timeout` first"
ALTER TABLE events ATTACH PARTITION events_09 FOR VALUES FROM ('2026-09-01') TO ('2026-10-01');
```

## Several modes in one statement

`ALTER TABLE` takes the strictest lock any of its subcommands needs on its table; the referenced table keeps the foreign key's.

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes, SHARE ROW EXCLUSIVE lock on `teams` blocks writes while the constraint checks every row of `users`"
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while `SET NOT NULL` scans it for NULLs"
ALTER TABLE users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES teams (id), ALTER COLUMN email SET NOT NULL;
```

## A lock timeout names the lock it waits for

```sql migration
-- error: [missing-concurrently]
-- error: [missing-lock-timeout] "SHARE lock on `users` blocks writes, and without `SET lock_timeout` first"
CREATE INDEX users_team ON users (team_id);
```

```toml
[tool.sqlty.rules.missing-lock-timeout]
max = "2s"
```

```sql migration
SET lock_timeout = '30s';
-- error: [missing-concurrently]
-- error: [missing-lock-timeout] "SHARE lock on `users` blocks writes, and with `lock_timeout` 30s, above the configured maximum of 2s"
CREATE INDEX users_team ON users (team_id);
```

## Locks the transaction holds

Rules about locks an earlier statement of the transaction took name the strictest lock held on each table.

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE users ADD COLUMN bio TEXT;
-- error: [unbatched-backfill]
-- error: [locked-backfill] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes until `COMMIT`"
UPDATE users SET bio = '' WHERE id < 100;
COMMIT;
```

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES teams (id) NOT VALID;
-- error: [constraint-scan] "SHARE ROW EXCLUSIVE lock on `users` and `teams` blocks writes until `COMMIT`, through the scan that validates `users_team`"
ALTER TABLE users VALIDATE CONSTRAINT users_team;
COMMIT;
```

```sql migration
SET lock_timeout = '1s';
BEGIN;
-- error: [missing-concurrently]
CREATE INDEX users_team ON users (team_id);
ALTER TABLE users ADD CONSTRAINT users_email_set CHECK (email <> '') NOT VALID;
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes until `COMMIT`, through the scan that validates `users_email_set`"
ALTER TABLE users VALIDATE CONSTRAINT users_email_set;
COMMIT;
```

`multi-table-lock` names the new table's lock after the ones held.

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE users ADD COLUMN bio TEXT;
-- error: [missing-concurrently]
-- error: [multi-table-lock] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes, SHARE lock on `teams` blocks writes until `COMMIT`"
CREATE INDEX teams_name ON teams (name);
COMMIT;
```

## A table the migration creates

A new table is empty, so no lock on it is named.

```sql migration
SET lock_timeout = '1s';
CREATE TABLE notes (id BIGINT PRIMARY KEY, body TEXT);
-- error:
ALTER TABLE notes ALTER COLUMN body SET NOT NULL;
```
