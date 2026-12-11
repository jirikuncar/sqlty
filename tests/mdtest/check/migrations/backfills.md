# Backfills

`unbatched-backfill`, `locked-backfill`, `rerun-backfill` and `backfill-without-writer` report a data migration that touches many rows at once, under a lock that holds writers off, twice, or before the code writes the column; rows pinned by key and tables the migration creates are not reported.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
```

## Rows pinned by key are not a backfill

```sql migration
SET lock_timeout = '1s';
-- error:
UPDATE users SET email = 'a@example.com' WHERE id = 1;
DELETE FROM users WHERE id IN (2, 3);
```

## A pinned key in one branch of OR bounds nothing

```sql migration
SET lock_timeout = '1s';
-- error: [unbatched-backfill]
UPDATE users SET email = '' WHERE id = 1 OR email IS NULL;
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

## A table hinted as small

`table-rows` gives a table's approximate row count. A backfill of a table hinted under
10,000 rows is not reported, at once or under the lock of its transaction; other tables and
other rules are judged as before.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT);
CREATE TABLE teams (id BIGINT PRIMARY KEY, name TEXT);
CREATE SCHEMA app;
CREATE TABLE app.users (id BIGINT PRIMARY KEY, email TEXT);
```

```toml
[tool.sqlty.table-rows]
USERS = 250
```

```sql migration
SET lock_timeout = '1s';
-- error:
UPDATE users SET email = lower(email);
BEGIN;
SET LOCAL lock_timeout = '1s';
ALTER TABLE users ADD COLUMN handle TEXT;
UPDATE users SET handle = email WHERE id BETWEEN 1 AND 5000;
COMMIT;
-- error: [unbatched-backfill] "`teams`"
UPDATE teams SET name = lower(name);
-- error: [unbatched-backfill] "`app.users`"
UPDATE app.users SET email = lower(email);
-- error: [rerun-backfill] "`users`"
INSERT INTO users (id, email) SELECT id + 1000, email FROM users_import;
```

The hint follows the name a statement uses.

```sql migration
SET lock_timeout = '1s';
ALTER TABLE users RENAME TO members;
-- error: [unbatched-backfill] "`members`"
UPDATE members SET email = lower(email);
```

## A hint of 10,000 rows or more

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT);
CREATE SCHEMA app;
CREATE TABLE app.users (id BIGINT PRIMARY KEY, email TEXT);
```

```toml
[tool.sqlty.table-rows]
"public.users" = 10_000
"app.users" = 250
```

```sql migration
SET lock_timeout = '1s';
-- error: [unbatched-backfill] "`users`"
UPDATE users SET email = lower(email);
-- error:
UPDATE app.users SET email = lower(email);
```

## A quoted name keeps its case

```toml
[tool.sqlty.table-rows]
'"Users"' = 250
```

```sql migration
SET lock_timeout = '1s';
-- error: [unbatched-backfill] "`users`"
UPDATE users SET email = lower(email);
```
