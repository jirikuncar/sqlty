# Corpus: data-modifying statements

`RETURNING` yields the rows as stored, so its columns keep the table's nullability, except where the
statement itself writes a value that is never NULL, a `DEFAULT` fills the column, or a trigger may
clear it. A statement without `RETURNING` has no row type, and one that returns a column the table
does not have gives none. A parameter in `COALESCE($n, col)` takes the column's type and admits NULL,
since the column is the fallback.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE authors (id BIGSERIAL PRIMARY KEY, name TEXT NOT NULL, bio TEXT);
CREATE TABLE collections (
    id BIGSERIAL PRIMARY KEY,
    name TEXT NOT NULL,
    description TEXT,
    updated_at TIMESTAMPTZ NOT NULL DEFAULT now()
);
CREATE TABLE customers (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL,
    team_id UUID NOT NULL,
    deleted_at TIMESTAMPTZ
);
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, nick TEXT, age INTEGER);
CREATE TABLE admins (id INTEGER PRIMARY KEY, name TEXT NOT NULL, nick TEXT, age INTEGER NOT NULL);
CREATE TABLE customer_managers (
    customer_id UUID NOT NULL REFERENCES customers(id),
    user_id UUID NOT NULL
);
```

## RETURNING keeps the table's nullability

```sql
-- RETURNING reads the schema
INSERT INTO users (name) VALUES ('a') RETURNING id, name, nick, age
-- inferred: tuple[int, str, str | None, int | None]

UPDATE users SET nick = 'x' WHERE id = 1 RETURNING id, nick
-- inferred: tuple[int, str]

DELETE FROM users WHERE id = 1 RETURNING id, age
-- inferred: tuple[int, int | None]

INSERT INTO users (name) VALUES ('a') RETURNING *
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: nick: str | None (TEXT)
-- columns: age: int | None (INT)

-- A statement without `RETURNING` has no row type, and a column the table does not have gives none.
INSERT INTO users (name) VALUES ('a')
-- inferred: None

UPDATE users SET nick = 'x' WHERE id = 1
-- inferred: None

DELETE FROM users WHERE id = 1
-- inferred: None

INSERT INTO users (name) VALUES ('a') RETURNING nope
-- inferred: None

UPDATE users SET nick = 'x' WHERE id = 1 RETURNING nick, nope
-- inferred: None
```

### A column the statement writes

A column the statement writes with a value that is never NULL is not NULL in the
rows it returns. A placeholder can be bound to `None`, so a column written from one
stays nullable.

```sql
INSERT INTO users (id, name, nick) VALUES (1, 'a', 'b'), (2, 'c', upper('d')) RETURNING nick, age
-- inferred: tuple[str, int | None]

INSERT INTO users (id, name, nick) VALUES (1, 'a', 'b'), (2, 'c', NULL) RETURNING nick
-- inferred: tuple[str | None]

INSERT INTO users (id, name, nick) VALUES (1, 'a', %(nick)s) RETURNING nick
-- inferred: tuple[str | None]

INSERT INTO users (id, name, nick) SELECT id, name, name FROM admins RETURNING nick
-- inferred: tuple[str]

UPDATE users SET nick = name || '!', age = NULL WHERE id = 1 RETURNING nick, age
-- inferred: tuple[str, int | None]
```

### A conflicting row

A row that conflicts is returned as `DO UPDATE` leaves it: a column keeps its old
value unless `SET` writes it, from `EXCLUDED` or otherwise.

```sql
INSERT INTO users (id, name, nick, age) VALUES (1, 'a', 'b', 2)
ON CONFLICT (id) DO UPDATE SET nick = EXCLUDED.nick
RETURNING nick, age
-- inferred: tuple[str, int | None]

INSERT INTO users (id, name, nick) VALUES (1, 'a', 'b') ON CONFLICT DO NOTHING RETURNING nick
-- inferred: tuple[str]
```

## RETURNING a column's DEFAULT

A column an `INSERT` leaves out gets its `DEFAULT`, so it is not NULL in the rows
returned when the default never is. `VALUES` shorter than the table leaves out its
last columns, and `DEFAULT VALUES` all of them.

`schema.sql`:

```sql
CREATE TABLE posts (
    id SERIAL PRIMARY KEY,
    title TEXT,
    status TEXT DEFAULT 'draft',
    created_at TIMESTAMPTZ DEFAULT now(),
    edited_at TIMESTAMPTZ DEFAULT NULL,
    score INTEGER
);
ALTER TABLE posts ALTER COLUMN score SET DEFAULT 0;
ALTER TABLE posts ALTER COLUMN status DROP DEFAULT;
```

```sql
INSERT INTO posts (title) VALUES (%(title)s) RETURNING id, title, status, created_at, edited_at, score
-- columns: id: int (INT)
-- columns: title: str | None (TEXT)
-- columns: status: str | None (TEXT)
-- columns: created_at: datetime.datetime (TIMESTAMPTZ)
-- columns: edited_at: datetime.datetime | None (TIMESTAMPTZ)
-- columns: score: int (INT)

INSERT INTO posts VALUES (1, 'a') RETURNING created_at, score
-- inferred: tuple[datetime.datetime, int]

INSERT INTO posts (title, score) VALUES ('a', NULL) RETURNING created_at, score
-- inferred: tuple[datetime.datetime, int | None]

INSERT INTO posts DEFAULT VALUES RETURNING created_at
-- inferred: tuple[datetime.datetime]
```

## RETURNING after WHERE and ON CONFLICT

`DELETE` returns the rows its `WHERE` let through. `UPDATE` returns them as `SET`
leaves them: a column it sets is what it is set to, whatever `WHERE` proved.

```sql
DELETE FROM users WHERE nick = %(nick)s AND age IS DISTINCT FROM NULL RETURNING nick, age
-- inferred: tuple[str, int]

UPDATE users SET name = nick WHERE nick IS NOT NULL RETURNING name, nick
-- inferred: tuple[str, str]

UPDATE users SET nick = NULL WHERE nick IS NOT NULL RETURNING nick
-- inferred: tuple[str | None]
```

`EXCLUDED` and the target table are the same row type.

```sql
INSERT INTO users (id, name) VALUES (1, 'a')
ON CONFLICT (id) DO UPDATE SET nick = EXCLUDED.nick
RETURNING id, nick, coalesce(nick, name)
-- inferred: tuple[int, str | None, str]

INSERT INTO users (id, name) VALUES (1, 'a') ON CONFLICT DO NOTHING RETURNING age
-- inferred: tuple[int | None]
```

## RETURNING with a BEFORE row trigger

`RETURNING` returns the row after `BEFORE ... FOR EACH ROW` triggers have run, and
such a trigger can set any column to NULL. A column it may change stays nullable
unless the table declares it `NOT NULL`, which PostgreSQL checks after the trigger.

`schema.sql`:

```sql
CREATE TABLE progress (id INTEGER PRIMARY KEY, name TEXT NOT NULL, task TEXT);
CREATE TABLE edits (id INTEGER PRIMARY KEY, task TEXT);
CREATE TABLE logged (id INTEGER PRIMARY KEY, task TEXT);
CREATE TABLE dropped (id INTEGER PRIMARY KEY, task TEXT);
CREATE TRIGGER clear BEFORE INSERT OR UPDATE ON progress FOR EACH ROW EXECUTE FUNCTION clear_task();
CREATE TRIGGER clear_on_edit BEFORE UPDATE OF task ON edits FOR EACH ROW EXECUTE FUNCTION clear_task();
CREATE TRIGGER log AFTER INSERT ON logged FOR EACH ROW EXECUTE FUNCTION log_task();
CREATE TRIGGER audit BEFORE INSERT ON logged FOR EACH STATEMENT EXECUTE FUNCTION audit();
CREATE TRIGGER clear BEFORE INSERT ON dropped FOR EACH ROW EXECUTE FUNCTION clear_task();
DROP TRIGGER clear ON dropped;
```

```sql
INSERT INTO progress (id, name, task) VALUES (1, 'a', 'b') RETURNING name, task
-- inferred: tuple[str, str | None]

UPDATE progress SET task = 'a' WHERE id = 1 RETURNING task
-- inferred: tuple[str | None]

INSERT INTO progress (id, name, task) VALUES (1, 'a', 'b') ON CONFLICT (id) DO UPDATE SET task = EXCLUDED.task RETURNING task
-- inferred: tuple[str | None]
```

A `BEFORE UPDATE` trigger fires for `UPDATE` and for the `DO UPDATE` branch of an
upsert, not for a plain `INSERT`.

```sql
INSERT INTO edits (id, task) VALUES (1, 'a') RETURNING task
-- inferred: tuple[str]

UPDATE edits SET task = 'a' WHERE id = 1 RETURNING task
-- inferred: tuple[str | None]

INSERT INTO edits (id, task) VALUES (1, 'a') ON CONFLICT (id) DO UPDATE SET task = EXCLUDED.task RETURNING task
-- inferred: tuple[str | None]
```

`AFTER` and statement-level triggers cannot change the returned row, and a dropped
trigger no longer fires.

```sql
INSERT INTO logged (id, task) VALUES (1, 'a') RETURNING task
-- inferred: tuple[str]

INSERT INTO dropped (id, task) VALUES (1, 'a') RETURNING task
-- inferred: tuple[str]
```

## Tables and CTEs that feed RETURNING

A nullable column of the `FROM` or `USING` table, or of a CTE that feeds the statement, stays nullable
in the rows returned; the target's own `NOT NULL` columns stay non-null.

```sql
UPDATE users SET name = admins.name FROM admins WHERE admins.id = users.id RETURNING users.id, admins.nick, admins.age
-- inferred: tuple[int, str | None, int]

WITH stale AS (SELECT id, nick FROM users WHERE age IS NULL)
DELETE FROM users USING stale WHERE users.id = stale.id RETURNING users.id, stale.nick, users.age
-- inferred: tuple[int, str | None, int | None]

WITH incoming AS (SELECT id, name, nick FROM admins)
INSERT INTO users (id, name, nick) SELECT id, name, nick FROM incoming RETURNING id, nick, age
-- inferred: tuple[int, str | None, int | None]

WITH moved AS (DELETE FROM users WHERE id = $1 RETURNING id, nick, age)
SELECT id, nick, age FROM moved
-- inferred: tuple[int, str | None, int | None]

MERGE INTO users u USING admins a ON u.id = a.id
WHEN MATCHED THEN UPDATE SET age = a.age
WHEN NOT MATCHED THEN INSERT (id, name) VALUES (a.id, a.name)
RETURNING u.id, u.nick, u.age
-- inferred: tuple[int, str | None, int | None]
```

## RETURNING and COALESCE parameters

```sql
-- `COALESCE($2, name)` falls back to the stored NOT NULL name, so `$2` may be NULL and `name` stays non-null.
UPDATE authors SET name = COALESCE($2, name) WHERE id = $1 RETURNING id, name, bio
-- inferred: tuple[int, str, str | None]
-- params: 1: int (BIGINT)
-- params: 2: str (TEXT) NULL

-- The CTE exposes the RETURNING columns, and `$4` is typed by `CURRENT_TIMESTAMP`, a `timestamptz`.
WITH updated AS (
    UPDATE collections SET
        name = COALESCE($2, name),
        description = COALESCE($3, description),
        updated_at = COALESCE($4, CURRENT_TIMESTAMP)
    WHERE id = $1
    RETURNING id, name, description, updated_at
)
SELECT id, name, description, updated_at FROM updated
-- inferred: tuple[int, str, str | None, datetime.datetime]
-- params: 1: int (BIGINT)
-- params: 2: str (TEXT) NULL
-- params: 3: str (TEXT) NULL
-- params: 4: datetime.datetime (TIMESTAMPTZ) NULL

-- The inserted rows have the table's columns; `deleted_at` is not written and stays nullable.
WITH inserted AS (
    INSERT INTO customers (name, team_id) VALUES ($1, $2)
    RETURNING *
), managers AS (
    INSERT INTO customer_managers (customer_id, user_id)
    SELECT inserted.id, unnest($3::uuid[]) FROM inserted
)
SELECT c.id, c.name, c.team_id, c.deleted_at
FROM inserted AS c
-- inferred: tuple[uuid.UUID, str, uuid.UUID, datetime.datetime | None]
-- params: 1: str (TEXT) NOT NULL
-- params: 2: uuid.UUID (UUID) NOT NULL
-- params: 3: list[uuid.UUID] (ARRAY<UUID>)
```
