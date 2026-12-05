# Nullability: inference (all dialects)

A column that can be NULL infers `T | None`: a schema column without `NOT NULL` or
`PRIMARY KEY`, a column of the optional side of an outer join, an expression that can yield
NULL. Nullability is tracked next to the type, and only what the schema or the query proves
is optional: a column of unknown nullability keeps its plain type.

## Schema columns without NOT NULL

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    email TEXT NOT NULL,
    name TEXT,
    age INTEGER
);
```

```sql
SELECT id, email, name, age FROM users
-- inferred: tuple[int, str, str | None, int | None]

-- `SELECT *` expands to the same columns
SELECT * FROM users
-- columns: id: int (INT)
-- columns: email: str (TEXT)
-- columns: name: str | None (TEXT)
-- columns: age: int | None (INT)

-- A cast keeps the nullability of its operand:
SELECT id::BIGINT, age::BIGINT, (age) FROM users
-- inferred: tuple[int, int | None, int | None]
```

`rewrite` emits `T | None`, and `sqlty check` flags the old annotation as stale:

```python
from sqlty import SQL

q = "--sql\nSELECT id, name FROM users"
# rewritten: q = SQL[tuple[int, str | None]]("--sql\nSELECT id, name FROM users")
```

```python
from sqlty import SQL

# error: [narrow-type] "SQL[tuple[int, str]] should be SQL[tuple[int, str | None]]"
q = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users")
```

## Table-level and ALTER TABLE constraints

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE a (x INTEGER, y INTEGER, z INTEGER, PRIMARY KEY (x));
ALTER TABLE a ALTER COLUMN y SET NOT NULL;
```

```sql
SELECT x, y, z FROM a
-- inferred: tuple[int, int, int | None]
```

## Generated columns

A generated column is as nullable as the expression it is computed from.
`DROP EXPRESSION` makes it a plain column.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE people (
    first TEXT NOT NULL,
    last TEXT NOT NULL,
    nick TEXT,
    full_name TEXT GENERATED ALWAYS AS (first || ' ' || last) STORED,
    nick_or_first TEXT GENERATED ALWAYS AS (coalesce(nick, first)) STORED,
    upper_nick TEXT GENERATED ALWAYS AS (upper(nick)) STORED,
    initials TEXT GENERATED ALWAYS AS (left(first, 1) || left(last, 1)) STORED
);
ALTER TABLE people ALTER COLUMN initials DROP EXPRESSION;
```

```sql
SELECT full_name, nick_or_first, upper_nick, initials FROM people
-- columns: full_name: str (TEXT)
-- columns: nick_or_first: str (TEXT)
-- columns: upper_nick: str | None (TEXT)
-- columns: initials: str | None (TEXT)
```

### A generated column reading another

SQLite lets a generated column read another, which then stays nullable.

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "sqlite"
```

`schema.sql`:

```sql
CREATE TABLE people (
    first TEXT NOT NULL,
    upper_first TEXT AS (upper(first)),
    shout TEXT AS (upper_first || '!')
);
```

```sql
SELECT upper_first, shout FROM people
-- inferred: tuple[str, str | None]
```

## Casts without a schema stay non-optional

Nothing says `id` can be NULL, so a cast is not made optional.

```toml
[tool.sqlty]
```

```sql
SELECT id::INTEGER, name::TEXT FROM users
-- inferred: tuple[int, str]
```

## A bare NULL is None

A column that is the literal `NULL` is always NULL, so its row type is `None`. A cast gives
it a type, and a set operation takes the type of its other branches.

```toml
[tool.sqlty]
```

```sql
SELECT NULL, NULL AS nothing, (NULL), 1 AS id
-- inferred: tuple[None, None, None, int]

SELECT NULL::INTEGER, CAST(NULL AS TEXT)
-- inferred: tuple[int | None, str | None]

SELECT 1::INTEGER UNION ALL SELECT NULL
-- inferred: tuple[int | None]

SELECT NULL UNION ALL SELECT 'a'::TEXT
-- inferred: tuple[str | None]

SELECT NULL AS nothing ORDER BY 1
-- inferred: tuple[None]

-- Next to a `*`, `NULL` is `None` too.
SELECT *, NULL AS deleted FROM (SELECT 1::INTEGER AS id) AS t
-- inferred: tuple[int, None]

SELECT NULL AS kind, t.*, NULL AS deleted FROM (SELECT 1::INTEGER AS id) AS t
-- inferred: tuple[None, int, None]

WITH t AS (SELECT 1) SELECT NULL FROM t
-- inferred: tuple[None]
```

Only a result column written as `NULL` is `None`. A column read from a derived table, or a
`*` over one, stays untyped like any column whose values sqlty cannot know.

```sql
SELECT x FROM (SELECT NULL AS x) AS t
-- inferred: None

SELECT * FROM (SELECT NULL AS x) AS t
-- inferred: None
```

## Outer joins null-extend the optional side

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, title TEXT NOT NULL);
CREATE TABLE tags (post_id INTEGER NOT NULL, tag TEXT NOT NULL);
```

A `LEFT JOIN` makes every column of the right relation optional, even `NOT NULL` ones.

```sql
SELECT u.id, u.name, p.id, p.title FROM users u LEFT JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int, str, int | None, str | None]

-- `RIGHT JOIN` null-extends the left side, `FULL JOIN` both.
SELECT u.id, p.id FROM users u RIGHT JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int | None, int]

SELECT u.id, p.id FROM users u FULL JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int | None, int | None]

-- An inner join and a cross join null-extend nothing.
SELECT u.id, p.id FROM users u JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int, int]
```

## Nested outer joins

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL);
CREATE TABLE tags (post_id INTEGER NOT NULL, tag TEXT NOT NULL);
```

Each outer join extends the relation it adds; the earlier ones stay as they were.

```sql
SELECT u.id, p.id, t.tag
FROM users u
LEFT JOIN posts p ON p.user_id = u.id
LEFT JOIN tags t ON t.post_id = p.id
-- inferred: tuple[int, int | None, str | None]

-- An outer join to a parenthesised group null-extends all of the group.
SELECT u.id, p.id, t.tag
FROM users u
LEFT JOIN (posts p JOIN tags t ON t.post_id = p.id) ON p.user_id = u.id
-- inferred: tuple[int, int | None, str | None]

-- An inner join after a `RIGHT JOIN` keeps the null-extension of the left side.
SELECT u.id, p.id, t.tag
FROM users u
RIGHT JOIN posts p ON p.user_id = u.id
JOIN tags t ON t.post_id = p.id
-- inferred: tuple[int | None, int, str]
```

## Derived tables, CTEs and views carry their nullability

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, nick TEXT);
CREATE VIEW nicknames AS SELECT id, nick FROM users;
CREATE TABLE posts (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL);
```

```sql
SELECT id, nick FROM nicknames
-- inferred: tuple[int, str | None]

WITH u AS (SELECT id, nick FROM users) SELECT id, nick FROM u
-- inferred: tuple[int, str | None]

SELECT d.id, d.nick FROM (SELECT id, nick FROM users) d
-- inferred: tuple[int, str | None]

-- A derived table on the optional side of an outer join is optional as a whole.
SELECT p.id, d.id FROM posts p LEFT JOIN (SELECT id FROM users) d ON d.id = p.user_id
-- inferred: tuple[int, int | None]
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT NOT NULL AUTO_INCREMENT PRIMARY KEY, name VARCHAR(50));
CREATE TABLE posts (id INT NOT NULL, user_id INT NOT NULL);
```

```sql
SELECT u.id, u.name, p.id FROM users u LEFT JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int, str | None, int | None]
```

## SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE posts (id INTEGER NOT NULL, user_id INTEGER NOT NULL);
```

```sql
SELECT u.id, u.name, p.id FROM users u LEFT JOIN posts p ON p.user_id = u.id
-- inferred: tuple[int, str | None, int | None]
```
