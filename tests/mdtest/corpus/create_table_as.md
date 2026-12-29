# Corpus: CREATE TABLE ... AS

A table created from a query keeps its column names and types; PostgreSQL and SQLite drop `NOT NULL`,
MySQL keeps it where the query cannot return NULL.

## PostgreSQL

No constraints carry over, so a `CHECK`-limited value may now be any text. `WITH NO DATA` still creates the
columns, an `ALTER TABLE` makes them unknown, and a `NULL` column stays untyped.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL CHECK (name <> ''), age INTEGER, role TEXT NOT NULL CHECK (role IN ('admin', 'member')));
CREATE TABLE users_backup AS SELECT id, name, role, 'v1' AS version FROM users;
CREATE TABLE IF NOT EXISTS user_ids AS SELECT id FROM users WITH NO DATA;
CREATE TABLE altered AS SELECT id FROM users;
CREATE TABLE blank AS SELECT id, NULL AS note FROM users;
ALTER TABLE altered ADD COLUMN note TEXT;
```

```sql
SELECT * FROM users_backup
-- columns: id: int | None (INT)
-- columns: name: str | None (TEXT)
-- columns: role: str | None (TEXT)
-- columns: version: str | None (TEXT)

SELECT * FROM user_ids
-- inferred: tuple[int | None]

SELECT id, note FROM altered
-- inferred: None

SELECT * FROM blank
-- inferred: tuple[int | None, str | None]

-- A `NULL` in `RETURNING` is `None`, after a `WITH` too.
WITH old AS (SELECT id FROM blank) INSERT INTO blank (id) SELECT id FROM old RETURNING id, NULL AS note
-- inferred: tuple[int | None, None]
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT NOT NULL, name TEXT NOT NULL, note TEXT);
CREATE TABLE users_backup AS SELECT id, name, note, 'v1' AS version FROM users;
CREATE TABLE user_ids SELECT id FROM users;
```

```sql
SELECT * FROM users_backup
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: note: str | None (TEXT)
-- columns: version: str (TEXT)

SELECT * FROM user_ids
-- columns: id: int (INT)
```

## SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL CHECK (name IN ('a', 'b')), age INTEGER);
CREATE TABLE users_backup AS SELECT id, name, age, 'v1' AS version FROM users;
```

```sql
SELECT * FROM users_backup
-- columns: id: int | None (INT)
-- columns: name: str | None (TEXT)
-- columns: age: int | None (INT)
-- columns: version: str | None (TEXT)
```
