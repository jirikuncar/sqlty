# Fixes of the migration rules

`sqlty breaking --fix` writes the safe statement where it follows from the reported one and the
migrations before it, and leaves the rest for you to edit.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
CREATE TABLE sessions (id BIGINT PRIMARY KEY, user_id BIGINT REFERENCES users (id));
CREATE TABLE tokens (id BIGINT PRIMARY KEY, session_id BIGINT REFERENCES sessions (id));
CREATE SCHEMA audit;
CREATE TABLE audit.events (id BIGINT PRIMARY KEY, kind TEXT);
CREATE TABLE audit."Order" (id BIGINT PRIMARY KEY, event_id BIGINT REFERENCES audit.events (id));
CREATE INDEX users_team ON users (team_id);
CREATE INDEX users_email_team ON users (email, team_id);
CREATE TABLE visits (id BIGINT, user_id BIGINT, at DATE) PARTITION BY RANGE (at);
CREATE INDEX visits_at ON visits (at);
```

## Index builds and drops run `CONCURRENTLY`

```sql migration
SET lock_timeout = '2s';
CREATE INDEX users_email ON users (email);
create unique index users_lower on users (lower(email)) where email is not null;
DROP INDEX IF EXISTS users_team;
-- fixed: SET lock_timeout = '2s';
-- fixed: CREATE INDEX CONCURRENTLY users_email ON users (email);
-- fixed: create unique index concurrently users_lower on users (lower(email)) where email is not null;
-- fixed: DROP INDEX CONCURRENTLY IF EXISTS users_team;
```

The fixed migration reports nothing:

```sql migration
-- error:
SET lock_timeout = '2s';
CREATE INDEX CONCURRENTLY users_email ON users (email);
create unique index concurrently users_lower on users (lower(email)) where email is not null;
DROP INDEX CONCURRENTLY IF EXISTS users_team;
```

### `IF NOT EXISTS` becomes a drop of a leftover first

```sql migration
SET lock_timeout = '2s';
CREATE INDEX IF NOT EXISTS users_email ON users (email);
    CREATE INDEX CONCURRENTLY IF NOT EXISTS events_kind ON audit.events (kind);
-- fixed: SET lock_timeout = '2s';
-- fixed: DROP INDEX CONCURRENTLY IF EXISTS users_email;
-- fixed: CREATE INDEX CONCURRENTLY users_email ON users (email);
-- fixed:     DROP INDEX CONCURRENTLY IF EXISTS audit.events_kind;
-- fixed:     CREATE INDEX CONCURRENTLY events_kind ON audit.events (kind);
```

```sql migration
-- error:
SET lock_timeout = '2s';
DROP INDEX CONCURRENTLY IF EXISTS users_email;
CREATE INDEX CONCURRENTLY users_email ON users (email);
DROP INDEX CONCURRENTLY IF EXISTS audit.events_kind;
CREATE INDEX CONCURRENTLY events_kind ON audit.events (kind);
```

An index the migrations already created is not dropped to be built again:

```sql migration
SET lock_timeout = '2s';
CREATE INDEX IF NOT EXISTS users_team ON users (team_id);
CREATE INDEX CONCURRENTLY IF NOT EXISTS users_email_team ON users (email, team_id);
-- fixed: SET lock_timeout = '2s';
-- fixed: CREATE INDEX IF NOT EXISTS users_team ON users (team_id);
-- fixed: CREATE INDEX CONCURRENTLY IF NOT EXISTS users_email_team ON users (email, team_id);
```

### What `CONCURRENTLY` can't do is left as written

PostgreSQL drops one index at a time `CONCURRENTLY`, never with `CASCADE` nor an index of a
partitioned table, and builds none in a transaction block.

```sql migration
SET lock_timeout = '2s';
DROP INDEX users_team, users_email_team;
DROP INDEX users_team CASCADE;
DROP INDEX visits_at;
REINDEX INDEX users_team;
ALTER TABLE users ADD CONSTRAINT users_email_key UNIQUE (email);
BEGIN;
CREATE INDEX users_email ON users (email);
COMMIT;
-- fixed: SET lock_timeout = '2s';
-- fixed: DROP INDEX users_team, users_email_team;
-- fixed: DROP INDEX users_team CASCADE;
-- fixed: DROP INDEX visits_at;
-- fixed: REINDEX INDEX users_team;
-- fixed: ALTER TABLE users ADD CONSTRAINT users_email_key UNIQUE (email);
-- fixed: BEGIN;
-- fixed: CREATE INDEX users_email ON users (email);
-- fixed: COMMIT;
```

## Named constraints are added `NOT VALID`, then validated

A comment behind the statement stays on its line, and a missing last `;` is added.

```sql migration
SET lock_timeout = '2s';
ALTER TABLE sessions ADD CONSTRAINT sessions_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE; -- owner
ALTER TABLE visits ADD CONSTRAINT visits_user CHECK (user_id > 0);
ALTER TABLE users ADD CONSTRAINT users_team_positive CHECK (team_id > 0), ADD COLUMN bio TEXT
-- fixed: SET lock_timeout = '2s';
-- fixed: ALTER TABLE sessions ADD CONSTRAINT sessions_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE NOT VALID; -- owner
-- fixed: ALTER TABLE sessions VALIDATE CONSTRAINT sessions_user;
-- fixed: ALTER TABLE visits ADD CONSTRAINT visits_user CHECK (user_id > 0) NOT VALID;
-- fixed: ALTER TABLE visits VALIDATE CONSTRAINT visits_user;
-- fixed: ALTER TABLE users ADD CONSTRAINT users_team_positive CHECK (team_id > 0) NOT VALID, ADD COLUMN bio TEXT;
-- fixed: ALTER TABLE users VALIDATE CONSTRAINT users_team_positive;
```

```sql migration
-- error:
SET lock_timeout = '2s';
ALTER TABLE sessions ADD CONSTRAINT sessions_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE NOT VALID;
ALTER TABLE sessions VALIDATE CONSTRAINT sessions_user;
ALTER TABLE visits ADD CONSTRAINT visits_user CHECK (user_id > 0) NOT VALID;
ALTER TABLE visits VALIDATE CONSTRAINT visits_user;
ALTER TABLE users ADD CONSTRAINT users_team_positive CHECK (team_id > 0) NOT VALID, ADD COLUMN bio TEXT;
ALTER TABLE users VALIDATE CONSTRAINT users_team_positive;
```

### Unnamed constraints, partitioned tables and transactions are left as written

PostgreSQL names an unnamed constraint itself, so the fix has nothing to validate; before
PostgreSQL 18 a foreign key of a partitioned table can't be `NOT VALID`; in a transaction,
the validation would hold the lock the fix avoids; and a line of two statements stays one.

```sql migration
SET lock_timeout = '2s';
ALTER TABLE users ADD CHECK (id > 0);
ALTER TABLE users ALTER COLUMN email SET NOT NULL;
ALTER TABLE visits ADD CONSTRAINT visits_user FOREIGN KEY (user_id) REFERENCES users (id);
ALTER TABLE users ADD CONSTRAINT users_id CHECK (id > 0); ALTER TABLE users ADD COLUMN bio TEXT;
BEGIN;
ALTER TABLE sessions ADD CONSTRAINT sessions_user FOREIGN KEY (user_id) REFERENCES users (id);
COMMIT;
-- fixed: SET lock_timeout = '2s';
-- fixed: ALTER TABLE users ADD CHECK (id > 0);
-- fixed: ALTER TABLE users ALTER COLUMN email SET NOT NULL;
-- fixed: ALTER TABLE visits ADD CONSTRAINT visits_user FOREIGN KEY (user_id) REFERENCES users (id);
-- fixed: ALTER TABLE users ADD CONSTRAINT users_id CHECK (id > 0); ALTER TABLE users ADD COLUMN bio TEXT;
-- fixed: BEGIN;
-- fixed: ALTER TABLE sessions ADD CONSTRAINT sessions_user FOREIGN KEY (user_id) REFERENCES users (id);
-- fixed: COMMIT;
```

## A lock timeout needs `max`

The migration tool may set a timeout SQLTy can't see, so without `max` there is no fix.

```sql migration
ALTER TABLE users ADD COLUMN bio TEXT;
-- fixed: ALTER TABLE users ADD COLUMN bio TEXT;
```

### It goes before the first statement that blocks writes

```toml
[tool.sqlty.rules.missing-lock-timeout]
max = "500ms"
```

```sql migration
BEGIN;
  ALTER TABLE users ADD COLUMN bio TEXT;
COMMIT;
ALTER TABLE users ADD COLUMN age INT;
-- fixed: BEGIN;
-- fixed:   SET lock_timeout = '500ms';
-- fixed:   ALTER TABLE users ADD COLUMN bio TEXT;
-- fixed: COMMIT;
-- fixed: ALTER TABLE users ADD COLUMN age INT;
```

The timeout goes above the comments over the statement, so that an `ignore` still names it:

```sql migration
CREATE TABLE plans (id BIGINT);

-- every user has a plan
-- sqlty: ignore[add-required-column]
ALTER TABLE users ADD COLUMN plan BIGINT NOT NULL;
-- fixed: CREATE TABLE plans (id BIGINT);
-- fixed:
-- fixed: SET lock_timeout = '500ms';
-- fixed: -- every user has a plan
-- fixed: -- sqlty: ignore[add-required-column]
-- fixed: ALTER TABLE users ADD COLUMN plan BIGINT NOT NULL;
```

### Not before an index build that `--fix` makes concurrent

A timeout that expires while `CREATE INDEX CONCURRENTLY` waits leaves an invalid index.

```toml
[tool.sqlty.rules.missing-lock-timeout]
max = "500ms"
```

```sql migration
CREATE INDEX users_email ON users (email);
-- fixed: CREATE INDEX CONCURRENTLY users_email ON users (email);
```

```sql migration
CREATE INDEX IF NOT EXISTS users_email ON users (email);
ALTER TABLE users ADD COLUMN bio TEXT;
-- fixed: DROP INDEX CONCURRENTLY IF EXISTS users_email;
-- fixed: CREATE INDEX CONCURRENTLY users_email ON users (email);
-- fixed: SET lock_timeout = '500ms';
-- fixed: ALTER TABLE users ADD COLUMN bio TEXT;
```

```sql migration
-- error:
DROP INDEX CONCURRENTLY IF EXISTS users_email;
CREATE INDEX CONCURRENTLY users_email ON users (email);
SET lock_timeout = '500ms';
ALTER TABLE users ADD COLUMN bio TEXT;
```

An index build that stays as it is needs the timeout:

```sql migration
-- sqlty: ignore[missing-concurrently]
CREATE INDEX users_email ON users (email);
-- fixed: SET lock_timeout = '500ms';
-- fixed: -- sqlty: ignore[missing-concurrently]
-- fixed: CREATE INDEX users_email ON users (email);
```

### A timeout above `max` is lowered to it

```toml
[tool.sqlty.rules.missing-lock-timeout]
max = "500ms"
```

```sql migration
SET lock_timeout = '30s';
ALTER TABLE users ADD COLUMN bio TEXT;
-- fixed: SET lock_timeout = '500ms';
-- fixed: ALTER TABLE users ADD COLUMN bio TEXT;
```

Every one in the file, reported or not, as the rule reports a file once:

```sql migration
SET lock_timeout = '30s';
ALTER TABLE users ADD COLUMN bio TEXT;
RESET lock_timeout;
ALTER TABLE users ADD COLUMN age INT;
SET lock_timeout = '1s';
ALTER TABLE users ADD COLUMN city TEXT;
-- fixed: SET lock_timeout = '500ms';
-- fixed: ALTER TABLE users ADD COLUMN bio TEXT;
-- fixed: RESET lock_timeout;
-- fixed: SET lock_timeout = '500ms';
-- fixed: ALTER TABLE users ADD COLUMN age INT;
-- fixed: SET lock_timeout = '500ms';
-- fixed: ALTER TABLE users ADD COLUMN city TEXT;
```

## `TRUNCATE` names what `CASCADE` empties

```sql migration
SET lock_timeout = '2s';
TRUNCATE users CASCADE;
TRUNCATE TABLE ONLY sessions RESTART IDENTITY CASCADE;
TRUNCATE audit.events CASCADE;
TRUNCATE unknown CASCADE;
-- fixed: SET lock_timeout = '2s';
-- fixed: TRUNCATE users, sessions, tokens;
-- fixed: TRUNCATE TABLE ONLY sessions, tokens RESTART IDENTITY;
-- fixed: TRUNCATE audit.events, audit."Order";
-- fixed: TRUNCATE unknown CASCADE;
```

```sql migration
-- error:
SET lock_timeout = '2s';
TRUNCATE users, sessions, tokens;
TRUNCATE TABLE ONLY sessions, tokens RESTART IDENTITY;
TRUNCATE audit.events, audit."Order";
```

### Not where a foreign key may be gone

Dropping a column with `CASCADE` drops the foreign keys to it, so `TRUNCATE` may empty fewer tables:

```sql migration
SET lock_timeout = '2s';
ALTER TABLE sessions DROP COLUMN id CASCADE;
TRUNCATE sessions CASCADE;
-- fixed: SET lock_timeout = '2s';
-- fixed: ALTER TABLE sessions DROP COLUMN id CASCADE;
-- fixed: TRUNCATE sessions CASCADE;
```

## In a tool's transaction only the lock timeout and `TRUNCATE` are fixed

```toml
[tool.sqlty.rules.missing-lock-timeout]
max = "2s"
```

```sql migration
-- +goose Up
CREATE INDEX users_email ON users (email);
ALTER TABLE users ADD CONSTRAINT users_id CHECK (id > 0);
-- +goose Down
DROP INDEX users_email;
-- fixed: -- +goose Up
-- fixed: SET lock_timeout = '2s';
-- fixed: CREATE INDEX users_email ON users (email);
-- fixed: ALTER TABLE users ADD CONSTRAINT users_id CHECK (id > 0);
-- fixed: -- +goose Down
-- fixed: DROP INDEX users_email;
```

### Without one, all are

```sql migration
-- +goose NO TRANSACTION
-- +goose Up
CREATE INDEX users_email ON users (email);
ALTER TABLE users ADD CONSTRAINT users_id CHECK (id > 0);
-- fixed: -- +goose NO TRANSACTION
-- fixed: -- +goose Up
-- fixed: CREATE INDEX CONCURRENTLY users_email ON users (email);
-- fixed: SET lock_timeout = '2s';
-- fixed: ALTER TABLE users ADD CONSTRAINT users_id CHECK (id > 0) NOT VALID;
-- fixed: ALTER TABLE users VALIDATE CONSTRAINT users_id;
```

### A file sent as one query stays one statement when it has to

A second statement would make the file a transaction, where PostgreSQL refuses `CONCURRENTLY`
and `VACUUM`.

```toml
[tool.sqlty]
migration-tool = "golang-migrate"

[tool.sqlty.rules.missing-lock-timeout]
max = "2s"
```

```sql migration
CREATE INDEX users_email ON users (email);
-- fixed: CREATE INDEX CONCURRENTLY users_email ON users (email);
```

```sql migration
CREATE INDEX CONCURRENTLY IF NOT EXISTS users_email ON users (email);
-- fixed: CREATE INDEX CONCURRENTLY IF NOT EXISTS users_email ON users (email);
```

```sql migration
VACUUM FULL users;
-- fixed: VACUUM FULL users;
```

```sql migration
ALTER TABLE users ADD CONSTRAINT users_id CHECK (id > 0);
-- fixed: SET lock_timeout = '2s';
-- fixed: ALTER TABLE users ADD CONSTRAINT users_id CHECK (id > 0);
```
