# Migrations

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
```

## A column with an inline unique constraint

```sql migration
SET lock_timeout = '1s';
-- error: [missing-concurrently] "the constraint builds its index under an ACCESS EXCLUSIVE lock on `users`"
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
-- error: [table-rewrite] "`VACUUM FULL` rewrites the table"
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

## A pg_dump schema

```sql migration
--
-- PostgreSQL database dump
--

CREATE INDEX users_email ON public.users USING btree (email);
-- error:
ALTER TABLE ONLY public.users ADD CONSTRAINT users_team FOREIGN KEY (team_id) REFERENCES public.users(id);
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
-- error: [missing-concurrently] "`CREATE INDEX` blocks writes to `users_archive`"
CREATE INDEX users_archive_email ON users_archive (email);
```

## Attaching a partition

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "`ATTACH PARTITION` scans `events_09` for rows outside its bounds"
ALTER TABLE events ATTACH PARTITION events_09 FOR VALUES FROM ('2026-09-01') TO ('2026-10-01');
ALTER TABLE events_10 ADD CONSTRAINT events_10_at CHECK (at IS NOT NULL) NOT VALID;
ALTER TABLE events_10 VALIDATE CONSTRAINT events_10_at;
ALTER TABLE events_10 ADD CONSTRAINT events_10_bounds CHECK (at >= '2026-10-01' AND at < '2026-11-01') NOT VALID;
ALTER TABLE events_10 VALIDATE CONSTRAINT events_10_bounds;
ALTER TABLE events ATTACH PARTITION events_10 FOR VALUES FROM ('2026-10-01') TO ('2026-11-01');
```

## A new partition scans the default partition

```sql migration
SET lock_timeout = '1s';
-- error: [constraint-scan] "`ATTACH PARTITION` scans `events_rest`"
ALTER TABLE events ATTACH PARTITION events_rest DEFAULT;
-- error: [constraint-scan] "a new partition of `events` scans its default partition `events_rest`"
CREATE TABLE events_10 PARTITION OF events FOR VALUES FROM ('2026-10-01') TO ('2026-11-01');
```

## TRUNCATE CASCADE of a table no foreign key references

```sql migration
SET lock_timeout = '1s';
-- error:
TRUNCATE users CASCADE;
```

## A new enum value in a column list that doesn't name its type

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
CREATE TYPE mood AS ENUM ('ok');
ALTER TABLE users ADD COLUMN mood mood;
COMMIT;
BEGIN;
ALTER TYPE mood ADD VALUE 'meh';
-- error:
UPDATE "users" SET email = 'meh' WHERE id = 1;
COMMIT;
```

## A new enum value in a column of another table

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
CREATE TYPE feeling AS ENUM ('ok');
CREATE TABLE feelings (feeling feeling);
COMMIT;
BEGIN;
ALTER TYPE feeling ADD VALUE 'meh';
-- error:
UPDATE users feeling SET email = 'meh' WHERE feeling.id = 1;
COMMIT;
```

## Reindexing a table the migration creates

```sql migration
SET lock_timeout = '1s';
CREATE TABLE drafts (id BIGINT PRIMARY KEY);
-- error:
REINDEX TABLE drafts;
```

## A NOT NULL check alone does not bound a partition

```sql migration
SET lock_timeout = '1s';
ALTER TABLE events_11 ADD CONSTRAINT events_11_at CHECK (at IS NOT NULL) NOT VALID;
ALTER TABLE events_11 VALIDATE CONSTRAINT events_11_at;
-- error: [constraint-scan] "`ATTACH PARTITION` scans `events_11`"
ALTER TABLE events ATTACH PARTITION events_11 FOR VALUES FROM ('2026-11-01') TO ('2026-12-01');
```

## Rows pinned by key are not a backfill

```sql migration
SET lock_timeout = '1s';
-- error:
UPDATE users SET email = 'a@example.com' WHERE id = 1;
DELETE FROM users WHERE id IN (2, 3);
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

## Attaching a partition locks the partition

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
-- error: [constraint-scan] "`ATTACH PARTITION` scans `events_09`"
ALTER TABLE events ATTACH PARTITION events_09 FOR VALUES FROM ('2026-09-01') TO ('2026-10-01');
-- error: [locked-backfill] "locks `events_09` against writes"
UPDATE events_09 SET at = at WHERE at BETWEEN '2026-09-01' AND '2026-09-02';
COMMIT;
```

## A replica identity set in the same statement

```sql migration
SET lock_timeout = '1s';
-- error:
ALTER TABLE users DROP CONSTRAINT users_pkey, REPLICA IDENTITY FULL;
```

## Dropping the primary key column

```sql migration
SET lock_timeout = '1s';
-- error: [drop-primary-key] "`users` is left without a replica identity"
ALTER TABLE users DROP COLUMN id;
```

## A pinned key in one branch of OR bounds nothing

```sql migration
SET lock_timeout = '1s';
-- error: [unbatched-backfill]
UPDATE users SET email = '' WHERE id = 1 OR email IS NULL;
```

## A statement that needs two tables at once

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
-- error:
LOCK TABLE users, events;
COMMIT;
```

## An index rebuild holds its lock until the transaction ends

```sql migration
BEGIN;
SET LOCAL lock_timeout = '1s';
-- error: [missing-concurrently]
REINDEX INDEX users_pkey;
-- error: [locked-backfill] "locks `users` against writes"
UPDATE users SET email = '' WHERE id BETWEEN 1 AND 9;
COMMIT;
```

## Rows copied into a table that has rows

```sql migration
SET lock_timeout = '1s';
-- error: [rerun-backfill] "copies rows into `users` without `ON CONFLICT`"
INSERT INTO users (id, email) SELECT id + 1000, email FROM users_import;
-- error:
INSERT INTO users (id, email) SELECT id + 1000, email FROM users_import ON CONFLICT (id) DO NOTHING;
INSERT INTO users (id, email) SELECT i.id, i.email FROM users_import i LEFT JOIN users u ON u.id = i.id WHERE u.id IS NULL;
INSERT INTO users (id, email) VALUES (1, 'a');
CREATE TABLE users_copy (id BIGINT PRIMARY KEY, email TEXT);
INSERT INTO users_copy SELECT id, email FROM users;
```

### Once a new table has rows

```sql migration
SET lock_timeout = '1s';
CREATE TABLE users_copy (id BIGINT PRIMARY KEY, email TEXT);
INSERT INTO users_copy SELECT id, email FROM users WHERE id < 100;
-- error: [rerun-backfill] "`users_copy`"
INSERT INTO users_copy SELECT id, email FROM users WHERE id >= 100;
```

## Validating in the transaction that added the constraint

The `ADD CONSTRAINT` lock is held until `COMMIT`, through the scan.

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE users ADD CONSTRAINT users_email CHECK (email <> '') NOT VALID;
-- error: [constraint-scan] "validating `users_email` in the transaction that locked `users`"
ALTER TABLE users VALIDATE CONSTRAINT users_email;
COMMIT;
```

### Not after `COMMIT`

```sql migration
SET lock_timeout = '1s';
BEGIN;
ALTER TABLE users ADD CONSTRAINT users_email CHECK (email <> '') NOT VALID;
COMMIT;
-- error:
ALTER TABLE users VALIDATE CONSTRAINT users_email;
```

### Not without a transaction, nor for another table

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users ADD CONSTRAINT users_email CHECK (email <> '') NOT VALID;
-- error:
ALTER TABLE users VALIDATE CONSTRAINT users_email;
BEGIN;
ALTER TABLE users ADD CONSTRAINT users_id CHECK (id > 0) NOT VALID;
ALTER TABLE teams VALIDATE CONSTRAINT teams_name;
COMMIT;
```

### Not for a table the migration creates

```sql migration
SET lock_timeout = '1s';
BEGIN;
CREATE TABLE accounts (id BIGINT PRIMARY KEY);
ALTER TABLE accounts ADD CONSTRAINT accounts_id CHECK (id > 0) NOT VALID;
-- error:
ALTER TABLE accounts VALIDATE CONSTRAINT accounts_id;
COMMIT;
```

## Dropping a foreign key that acts on delete

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY);
CREATE TABLE teams (id BIGINT PRIMARY KEY);
CREATE TABLE orders (id BIGINT PRIMARY KEY, user_id BIGINT REFERENCES users (id) ON DELETE CASCADE, team_id BIGINT, CONSTRAINT orders_team FOREIGN KEY (team_id) REFERENCES teams (id) ON DELETE SET NULL ON UPDATE CASCADE);
CREATE TABLE notes (id BIGINT PRIMARY KEY, user_id BIGINT REFERENCES users (id));
```

```sql migration
SET lock_timeout = '1s';
-- error: [dropped-delete-action] "drops the foreign key of `orders` (user_id) to `users` with `ON DELETE CASCADE`"
ALTER TABLE orders DROP COLUMN user_id;
-- error: [dropped-delete-action] "`ON DELETE SET NULL ON UPDATE CASCADE`"
ALTER TABLE orders DROP CONSTRAINT orders_team;
-- error:
ALTER TABLE notes DROP COLUMN user_id;
```

### `DROP TABLE ... CASCADE` of the referenced table

```sql migration
SET lock_timeout = '1s';
-- error: [dropped-delete-action] "`users`"
DROP TABLE users CASCADE;
```

### Not when the table with the key goes, or the key comes back

```sql migration
SET lock_timeout = '1s';
-- error:
DROP TABLE orders;
ALTER TABLE notes ADD CONSTRAINT notes_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE NOT VALID;
ALTER TABLE notes DROP CONSTRAINT notes_user;
ALTER TABLE notes ADD CONSTRAINT notes_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE NOT VALID;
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
-- error: [locked-backfill] "locks `teams` against writes"
UPDATE teams SET name = '' WHERE id BETWEEN 1 AND 9;
COMMIT;
```

An index of a partitioned table can't be built `CONCURRENTLY`:

```sql migration
SET lock_timeout = '1s';
-- error:
CREATE INDEX events_at ON ONLY events (at);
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
-- error: [multi-table-lock] "locks `users` while this transaction still holds `teams`"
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
-- error: [multi-table-lock] "locks `users` while this transaction still holds `teams`"
DROP INDEX users_email;
COMMIT;
```

## A backfill of a column the code writes the table without

`app/q.py`:

```python
from sqlty import SQL

signup = SQL("--sql\nINSERT INTO users (id, email) VALUES (%s, %s)")
rename = SQL("--sql\nUPDATE users SET email = %s WHERE id = %s")
upsert = SQL("--sql\nINSERT INTO users (id) VALUES (%s) ON CONFLICT (id) DO UPDATE SET team_id = 1")
read = SQL("--sql\nSELECT id FROM users")
```

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users ADD COLUMN handle TEXT;
-- error: [backfill-without-writer] "fills `users.handle`, which `app/q.py:3` inserts into `users` without: rows it writes after the backfill have no `handle`; deploy code that writes `handle` first, then backfill"
UPDATE users SET handle = email WHERE id BETWEEN 1 AND 5000;
-- error: [backfill-without-writer] "fills `users.team_id`, which `app/q.py:3` inserts into `users` without: rows it writes after the backfill have no `team_id`; deploy code that writes `team_id` first, then backfill"
UPDATE users SET team_id = 1 WHERE id BETWEEN 1 AND 5000;
```

### An update of the column the backfill copies

An `UPDATE` that leaves the column out keeps its value, unless it changes what the
value was copied from.

`app/q.py`:

```python
from sqlty import SQL

rename = SQL("--sql\nUPDATE users SET email = %s WHERE id = %s")
move = SQL("--sql\nUPDATE users SET team_id = %s WHERE id = %s")
```

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users ADD COLUMN handle TEXT;
-- error: [backfill-without-writer] "fills `users.handle` from `email`, which `app/q.py:3` updates without `handle`: rows it changes after the backfill keep the old `handle`"
UPDATE users SET handle = lower(email) WHERE id BETWEEN 1 AND 5000;
```

### Not when every query writes the column, or none writes the table

`app/q.py`:

```python
from sqlty import SQL

signup = SQL("--sql\nINSERT INTO users (id, email, handle) VALUES (%s, %s, %s)")
everything = SQL("--sql\nINSERT INTO users VALUES (%s, %s, %s, %s)")
merged = SQL("--sql\nMERGE INTO users u USING teams t ON u.team_id = t.id WHEN MATCHED THEN DELETE")
other = SQL("--sql\nINSERT INTO teams (id) VALUES (%s)")
```

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users ADD COLUMN handle TEXT;
-- error:
UPDATE users SET handle = email WHERE id BETWEEN 1 AND 5000;
CREATE TABLE teams (id BIGINT PRIMARY KEY, name TEXT);
UPDATE teams SET name = 'x' WHERE id BETWEEN 1 AND 5000;
```

### Not for a column with a default or a table with a row trigger

`app/q.py`:

```python
from sqlty import SQL

signup = SQL("--sql\nINSERT INTO users (id, email) VALUES (%s, %s)")
```

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users ADD COLUMN plan TEXT DEFAULT 'free';
ALTER TABLE users ADD COLUMN handle TEXT;
ALTER TABLE users ALTER COLUMN handle SET DEFAULT '';
-- error:
UPDATE users SET plan = 'pro', handle = email WHERE id BETWEEN 1 AND 5000;
```

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users ADD COLUMN handle TEXT;
CREATE TRIGGER users_handle BEFORE INSERT OR UPDATE ON users FOR EACH ROW EXECUTE FUNCTION set_handle();
-- error:
UPDATE users SET handle = email WHERE id BETWEEN 1 AND 5000;
```

### Once the default is dropped

`app/q.py`:

```python
from sqlty import SQL

signup = SQL("--sql\nINSERT INTO users (id, email) VALUES (%s, %s)")
```

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users ADD COLUMN handle TEXT DEFAULT '';
ALTER TABLE users ALTER COLUMN handle DROP DEFAULT;
-- error: [backfill-without-writer] "fills `users.handle`"
UPDATE users SET handle = email WHERE id BETWEEN 1 AND 5000;
```

### Rows copied into a new table

`app/q.py`:

```python
from sqlty import SQL

signup = SQL("--sql\nINSERT INTO accounts (id) VALUES (%s)")
```

```sql migration
SET lock_timeout = '1s';
CREATE TABLE accounts (id BIGINT PRIMARY KEY, email TEXT);
-- error: [backfill-without-writer] "fills `accounts.email`, which `app/q.py:3` inserts into `accounts` without: rows it writes after the backfill have no `email`; deploy code that writes `email` first, then backfill"
INSERT INTO accounts (id, email) SELECT id, email FROM users ON CONFLICT (id) DO NOTHING;
```

## Schema style

### Off by default

```sql migration
-- error:
CREATE TABLE users (id SERIAL PRIMARY KEY, created_at TIMESTAMP);
```

### Every rule of the group at once, a rule's own severity winning

```toml
[tool.sqlty.rules]
schema-style = "warn"
prefer-text = "ignore"
```

`against.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, name VARCHAR(50));
```

```sql migration
SET lock_timeout = '1s';
CREATE TABLE users (id SERIAL PRIMARY KEY, name VARCHAR(50));
-- error: [prefer-identity] "key `id` is `smallint`, which runs out at 32767: declare it `BIGINT GENERATED ALWAYS AS IDENTITY` (PostgreSQL 10 or later)"
CREATE TABLE teams (id SMALLINT, name VARCHAR(50), PRIMARY KEY (id));
-- error: [prefer-identity] "identity `id` is `int`, which runs out at 2147483647: declare it `BIGINT GENERATED ALWAYS AS IDENTITY` (PostgreSQL 10 or later)"
-- error: [prefer-timestamptz] "`at` is `timestamp without time zone[]`, a time without its zone that each session reads in its own: declare it `TIMESTAMPTZ`"
-- error: [reg-type-column] "`fn` is `regprocedure`, whose stored OIDs `pg_upgrade` cannot carry over, so it refuses the database: store an `oid` or the object's name"
CREATE TABLE logs (id INT GENERATED ALWAYS AS IDENTITY, at TIMESTAMP WITHOUT TIME ZONE[], fn pg_catalog.regprocedure);
ALTER TABLE users ADD COLUMN seen_at TIMESTAMPTZ, ADD COLUMN owner REGCLASS, ADD COLUMN bio VARCHAR, ADD COLUMN rank INT;
-- error: [prefer-timestamptz] "`added_at` is `timestamp(3)`, a time without its zone that each session reads in its own: declare it `TIMESTAMPTZ`"
-- error: [prefer-timestamptz] "`name` is `timestamp`, a time without its zone that each session reads in its own: declare it `TIMESTAMPTZ`"
-- error: [table-rewrite] "changing `name` to TIMESTAMP rewrites `users` and its indexes under an ACCESS EXCLUSIVE lock: add a new column, backfill it and switch over"
ALTER TABLE users ADD COLUMN added_at TIMESTAMP(3), ALTER COLUMN name TYPE TIMESTAMP;
CREATE TYPE region AS ENUM ('eu', 'us');
CREATE TABLE memberships (user_id INT REFERENCES users, team_id INT REFERENCES teams, home region, PRIMARY KEY (user_id, team_id));
CREATE TABLE profiles (user_id INT PRIMARY KEY REFERENCES users);
CREATE TABLE settings (user_id INT, PRIMARY KEY (user_id), FOREIGN KEY (user_id) REFERENCES users);
CREATE DOMAIN handle AS TEXT;
-- error: [domain-check] "changing the `CHECK` of a domain checks every column of every table that uses it: put the `CHECK` on the table"
CREATE DOMAIN positive AS INT NOT NULL CHECK (VALUE > 0);
DROP TABLE logs;
-- error: [drop-schema-or-database] "`DROP DATABASE` deletes everything in it at once: run it as a separate, reviewed step, not in a migration"
DROP DATABASE IF EXISTS scratch;
```

### Fixes that change only the type

```toml
[tool.sqlty.rules]
schema-style = "warn"
```

```sql migration
CREATE TABLE events (id serial PRIMARY KEY, at TIMESTAMP(3) WITHOUT TIME ZONE NOT NULL, seen timestamp[], until TIMESTAMP DEFAULT now()::timestamp, "timestamp" TEXT);
ALTER TABLE events ADD COLUMN IF NOT EXISTS done timestamp without time zone, ADD COLUMN big BIGSERIAL;
ALTER TABLE events ALTER COLUMN until TYPE TIMESTAMP;
CREATE TABLE logs (id SERIAL, at TIMESTAMP) PARTITION BY RANGE (at);
-- fixed: CREATE TABLE events (id bigint generated by default as identity PRIMARY KEY, at TIMESTAMPTZ(3) NOT NULL, seen timestamptz[], until TIMESTAMPTZ DEFAULT now()::timestamp, "timestamp" TEXT);
-- fixed: ALTER TABLE events ADD COLUMN IF NOT EXISTS done timestamptz, ADD COLUMN big BIGINT GENERATED BY DEFAULT AS IDENTITY;
-- fixed: ALTER TABLE events ALTER COLUMN until TYPE TIMESTAMP;
-- fixed: CREATE TABLE logs (id SERIAL, at TIMESTAMP) PARTITION BY RANGE (at);
```

## Security

### Every rule of the group at once

```toml
[tool.sqlty.rules]
security = "warn"
```

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT NOT NULL);
GRANT SELECT ON users TO PUBLIC;
```

```sql migration
SET lock_timeout = '1s';
GRANT SELECT ON users TO PUBLIC;
-- error: [broad-grant] "`GRANT ALL` also gives `TRUNCATE`, `REFERENCES` and `TRIGGER`: grant only the privileges the role uses, such as `SELECT, INSERT, UPDATE`"
GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO app;
GRANT SELECT ON users TO app;
-- error: [privileged-role] "gives the role `CREATEROLE`, `REPLICATION`, which skip privileges or row-level security that guard the data: grant an application role only what it uses"
-- error: [role-password] "a password in a schema file is in the repository and every copy of it: set it outside the migrations, with `\password` or from a secret store"
CREATE USER ops CREATEROLE REPLICATION ENCRYPTED PASSWORD 'SCRAM-SHA-256$4096:abc';
CREATE ROLE app NOSUPERUSER PASSWORD NULL;
ALTER ROLE app NOBYPASSRLS;
-- error: [role-password] "a password in a schema file is in the repository and every copy of it: set it outside the migrations, with `\password` or from a secret store"
ALTER USER app WITH PASSWORD 'x';
CREATE FUNCTION f() RETURNS int LANGUAGE sql SECURITY INVOKER AS $$ SELECT 1 $$;
CREATE FUNCTION g() RETURNS int LANGUAGE sql SECURITY DEFINER SET SEARCH_PATH TO pg_catalog AS $$ SELECT 1 $$;
-- error: [constant-check] "`CHECK (1 = 1)` is true or null for every row, so it rejects nothing: drop the part that always holds"
-- error: [constraint-scan] "adding the constraint checks every row of `users` while it blocks writes: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it"
ALTER TABLE users ADD CONSTRAINT always CHECK (1 = 1);
-- error: [constraint-scan] "adding the constraint checks every row of `users` while it blocks writes: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it"
ALTER TABLE users ADD CONSTRAINT nonempty CHECK (email = email);
-- error: [constraint-scan] "adding the constraint checks every row of `users` while it blocks writes: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it"
ALTER TABLE users ADD CONSTRAINT email_set CHECK ((email <> '') OR (id < 0));
```

## Row-level security policies

```toml
[tool.sqlty.rules]
security = "warn"
```

```sql schema
CREATE TABLE posts (id BIGINT PRIMARY KEY, author TEXT NOT NULL);
ALTER TABLE posts ENABLE ROW LEVEL SECURITY;
-- error: [permissive-policy] "policy `anyone_writes` on `posts` has `WITH CHECK` true for every row, so it lets every role it applies to through: compare a column with the session, or drop the policy"
CREATE POLICY anyone_writes ON posts FOR INSERT WITH CHECK (1 = 1 OR author = current_user);
CREATE POLICY gate ON posts AS RESTRICTIVE USING (true);
CREATE POLICY readers ON posts FOR SELECT USING (author = current_user);
-- error: [permissive-policy] "policy `readers` on `posts` has `USING` true for every row, so it lets every role it applies to through: compare a column with the session, or drop the policy"
ALTER POLICY readers ON posts USING (author = current_user OR true);
CREATE POLICY nulls ON posts USING (NULL = NULL);
-- error: [user-editable-policy] "policy `meta` on `posts` reads `user_metadata` from the JWT, which the user can change: read `app_metadata` or a table the user cannot write"
CREATE POLICY meta ON posts USING (author = (auth.jwt() -> 'user_metadata' ->> 'name'));
CREATE POLICY app ON posts USING (author = (auth.jwt() -> 'app_metadata' ->> 'name'));
-- error: [user-editable-policy] "policy `raw` on `posts` reads `user_metadata` from the JWT, which the user can change: read `app_metadata` or a table the user cannot write"
CREATE POLICY raw ON posts USING (author = (SELECT u.raw_user_meta_data ->> 'name' FROM auth.users AS u WHERE u.id = auth.uid()));
```
