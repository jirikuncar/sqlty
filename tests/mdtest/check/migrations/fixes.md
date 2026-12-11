# Fixes of the migration rules

`sqlty breaking --fix` writes the safe statement where it follows from the reported one
and the schema alone, and leaves the rest for you to edit.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
CREATE TABLE sessions (id BIGINT PRIMARY KEY, user_id BIGINT REFERENCES users (id));
CREATE TABLE tokens (id BIGINT PRIMARY KEY, session_id BIGINT REFERENCES sessions (id));
CREATE SCHEMA audit;
CREATE TABLE audit.events (id BIGINT PRIMARY KEY, kind TEXT);
CREATE INDEX users_team ON users (team_id);
CREATE INDEX users_email_team ON users (email, team_id);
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

## `IF NOT EXISTS` becomes a drop of a leftover first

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

## What `CONCURRENTLY` can't do is left as written

PostgreSQL drops one index at a time `CONCURRENTLY` and never with `CASCADE`, and a
concurrent build can't run in a transaction block. `REINDEX`, `DETACH PARTITION`,
`REFRESH MATERIALIZED VIEW` and a constraint that builds its index have no fix.

```sql migration
SET lock_timeout = '2s';
DROP INDEX users_team, users_email_team;
DROP INDEX users_team CASCADE;
REINDEX INDEX users_team;
ALTER TABLE users ADD CONSTRAINT users_email_key UNIQUE (email);
BEGIN;
CREATE INDEX users_email ON users (email);
COMMIT;
-- fixed: SET lock_timeout = '2s';
-- fixed: DROP INDEX users_team, users_email_team;
-- fixed: DROP INDEX users_team CASCADE;
-- fixed: REINDEX INDEX users_team;
-- fixed: ALTER TABLE users ADD CONSTRAINT users_email_key UNIQUE (email);
-- fixed: BEGIN;
-- fixed: CREATE INDEX users_email ON users (email);
-- fixed: COMMIT;
```

## Named constraints are added `NOT VALID`, then validated

```sql migration
SET lock_timeout = '2s';
ALTER TABLE sessions ADD CONSTRAINT sessions_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE;
ALTER TABLE users ADD CONSTRAINT users_team_positive CHECK (team_id > 0), ADD COLUMN bio TEXT
-- fixed: SET lock_timeout = '2s';
-- fixed: ALTER TABLE sessions ADD CONSTRAINT sessions_user FOREIGN KEY (user_id) REFERENCES users (id) ON DELETE CASCADE NOT VALID;
-- fixed: ALTER TABLE sessions VALIDATE CONSTRAINT sessions_user;
-- fixed: ALTER TABLE users ADD CONSTRAINT users_team_positive CHECK (team_id > 0) NOT VALID, ADD COLUMN bio TEXT;
-- fixed: ALTER TABLE users VALIDATE CONSTRAINT users_team_positive
```

## Unnamed constraints and transactions are left as written

PostgreSQL names an unnamed constraint itself, so the fix has nothing to validate; in a
transaction, the validation would hold the lock the fix avoids.

```sql migration
SET lock_timeout = '2s';
ALTER TABLE users ADD CHECK (id > 0);
ALTER TABLE users ALTER COLUMN email SET NOT NULL;
BEGIN;
ALTER TABLE sessions ADD CONSTRAINT sessions_user FOREIGN KEY (user_id) REFERENCES users (id);
COMMIT;
-- fixed: SET lock_timeout = '2s';
-- fixed: ALTER TABLE users ADD CHECK (id > 0);
-- fixed: ALTER TABLE users ALTER COLUMN email SET NOT NULL;
-- fixed: BEGIN;
-- fixed: ALTER TABLE sessions ADD CONSTRAINT sessions_user FOREIGN KEY (user_id) REFERENCES users (id);
-- fixed: COMMIT;
```

## A lock timeout before the first lock

```sql migration
CREATE INDEX CONCURRENTLY users_email ON users (email);
BEGIN;
  ALTER TABLE users ADD COLUMN bio TEXT;
COMMIT;
-- fixed: CREATE INDEX CONCURRENTLY users_email ON users (email);
-- fixed: BEGIN;
-- fixed:   SET lock_timeout = '2s';
-- fixed:   ALTER TABLE users ADD COLUMN bio TEXT;
-- fixed: COMMIT;
```

### The configured maximum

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

```sql migration
ALTER TABLE users ADD COLUMN bio TEXT;
-- fixed: SET lock_timeout = '500ms';
-- fixed: ALTER TABLE users ADD COLUMN bio TEXT;
```

## `TRUNCATE` names what `CASCADE` empties

```sql migration
SET lock_timeout = '2s';
TRUNCATE users CASCADE;
TRUNCATE TABLE ONLY sessions RESTART IDENTITY CASCADE;
TRUNCATE unknown CASCADE;
-- fixed: SET lock_timeout = '2s';
-- fixed: TRUNCATE users, sessions, tokens;
-- fixed: TRUNCATE TABLE ONLY sessions, tokens RESTART IDENTITY;
-- fixed: TRUNCATE unknown CASCADE;
```
