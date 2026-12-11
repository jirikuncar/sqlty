# Lock modes

A migration diagnostic about a lock names the PostgreSQL lock mode, the table it is taken on and what it blocks, from the [conflict table](https://www.postgresql.org/docs/17/explicit-locking.html#LOCKING-TABLES).

`against.sql`:

```sql
CREATE TABLE teams (id BIGINT PRIMARY KEY, name TEXT);
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
CREATE INDEX users_email ON users (email);
CREATE MATERIALIZED VIEW team_sizes AS SELECT team_id, count(*) AS n FROM users GROUP BY team_id;
```

## SHARE

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "SHARE lock on `users` blocks writes"
CREATE INDEX users_team ON users (team_id);
```

## SHARE ROW EXCLUSIVE on both tables of a foreign key

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "SHARE ROW EXCLUSIVE lock on `users` and `teams` blocks writes"
ALTER TABLE users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES teams (id);
```

## EXCLUSIVE

```sql migration
-- error: [missing-lock-timeout] "EXCLUSIVE lock on `users` blocks writes and `SELECT ... FOR UPDATE`"
LOCK TABLE users IN EXCLUSIVE MODE;
```

## ACCESS EXCLUSIVE

A `CHECK` constraint blocks reads too, unlike a foreign key.

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes"
ALTER TABLE users ADD CONSTRAINT users_email_set CHECK (email <> '');
```

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes"
ALTER TABLE users ALTER COLUMN email SET NOT NULL;
```

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes"
ALTER TABLE users ALTER COLUMN team_id TYPE TEXT;
```

```sql migration
-- error: [missing-lock-timeout] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes"
LOCK TABLE users;
```

`DROP INDEX` locks the index's table.

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes"
DROP INDEX users_email;
```

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "ACCESS EXCLUSIVE lock on `team_sizes` blocks reads and writes"
REFRESH MATERIALIZED VIEW team_sizes;
```

`REINDEX` locks the index ACCESS EXCLUSIVE, and the planner locks every index of a table it plans a query on, so it blocks reads of the table too.

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "ACCESS EXCLUSIVE lock on `users_email` blocks reads and writes"
REINDEX INDEX users_email;
```

## The strictest mode of the statement

`ALTER TABLE` takes the strictest lock any of its subcommands needs.

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes"
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes"
ALTER TABLE users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES teams (id), ALTER COLUMN email SET NOT NULL;
```

## A missing lock timeout names the lock it waits for

```sql migration
-- error: [missing-concurrently]
-- error: [missing-lock-timeout] "SHARE lock on `users` blocks writes"
CREATE INDEX users_team ON users (team_id);
```

## A lock the transaction holds

Rules about a lock an earlier statement of the transaction took name that lock.

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE users ADD COLUMN bio TEXT;
-- error: [unbatched-backfill]
-- error: [locked-backfill] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes"
UPDATE users SET bio = '' WHERE id < 100;
COMMIT;
```

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE users ADD CONSTRAINT users_email_set CHECK (email <> '') NOT VALID;
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes"
ALTER TABLE users VALIDATE CONSTRAINT users_email_set;
COMMIT;
```

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE users ADD COLUMN bio TEXT;
-- error: [missing-concurrently]
-- error: [multi-table-lock] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes"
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
