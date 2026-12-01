# PostgreSQL SELECT Queries

The row type comes from the casts in the select list, whatever the query around it looks like.

```toml
[tool.sqlty]
dialect = "postgres"
```

## Casts and joins

```sql
SELECT id::INTEGER, name::TEXT, email::VARCHAR FROM users
-- inferred: tuple[int, str, str]

-- Without casts there is no row type.
SELECT id, name, email FROM users
-- inferred: None

SELECT id::INTEGER, name::TEXT FROM users WHERE active = true
-- inferred: tuple[int, str]

SELECT u.id::INTEGER, u.name::TEXT, o.total::FLOAT
FROM users u
INNER JOIN orders o ON u.id = o.user_id
-- inferred: tuple[int, str, float]

SELECT
    u.id::INTEGER,
    u.name::TEXT,
    p.title::TEXT,
    c.content::TEXT
FROM users u
JOIN posts p ON u.id = p.user_id
JOIN comments c ON p.id = c.post_id
-- inferred: tuple[int, str, str, str]

SELECT
    u.id::INTEGER,
    u.name::TEXT,
    COALESCE(COUNT(o.id), 0)::INTEGER
FROM users u
LEFT JOIN orders o ON u.id = o.user_id
GROUP BY u.id, u.name
-- inferred: tuple[int, str, int]

SELECT 1::INTEGER, 'hello'::TEXT
-- inferred: tuple[int, str]
```

## Subqueries

```sql
SELECT
    id::INTEGER,
    name::TEXT,
    (SELECT COUNT(*) FROM orders WHERE user_id = users.id)::INTEGER
FROM users
-- inferred: tuple[int, str, int]

-- The cast can sit inside the subquery.
SELECT
    u.id::INTEGER,
    u.name::TEXT,
    (SELECT COUNT(*)::INTEGER FROM posts WHERE user_id = u.id)
FROM users u
-- inferred: tuple[int, str, int]

SELECT
    u.id::INTEGER,
    u.name::TEXT
FROM users u
WHERE EXISTS (
    SELECT 1 FROM posts WHERE user_id = u.id
)
-- inferred: tuple[int, str]

SELECT
    id::INTEGER,
    name::TEXT
FROM users
WHERE id IN (SELECT user_id FROM active_sessions)
-- inferred: tuple[int, str]
```

## SELECT ALL before a subquery

`ALL` after `SELECT` is the set quantifier, not the `ALL` comparison, so
`SELECT ALL(SELECT 1)` returns the subquery's integer in PostgreSQL, MySQL and SQLite.

```sql
SELECT ALL(SELECT 1)
-- inferred: tuple[int]
```

## Clauses and expressions

`COALESCE` over nullable columns is non-null, and `NULLIF` is nullable.

```sql
SELECT DISTINCT category::TEXT, COUNT(*)::INTEGER
FROM products
GROUP BY category
-- inferred: tuple[str, int]

SELECT id::INTEGER, name::TEXT FROM users LIMIT 10 OFFSET 20
-- inferred: tuple[int, str]

SELECT id::INTEGER, name::TEXT, created_at::TIMESTAMP
FROM users
ORDER BY created_at DESC
-- inferred: tuple[int, str, datetime.datetime]

SELECT
    id::INTEGER,
    CASE WHEN active THEN 'active'::TEXT ELSE 'inactive'::TEXT END
FROM users
-- inferred: tuple[int, str]

-- The cast can also wrap the whole `CASE`.
SELECT
    id::INTEGER,
    CASE
        WHEN score > 90 THEN 'A'
        WHEN score > 80 THEN 'B'
        ELSE 'C'
    END::TEXT
FROM students
-- inferred: tuple[int, str]

SELECT
    id::INTEGER,
    COALESCE(nickname, username)::TEXT,
    COALESCE(balance, 0.0)::FLOAT
FROM users
-- inferred: tuple[int, str, float]

SELECT
    id::INTEGER,
    NULLIF(status, 'deleted')::TEXT
FROM records
-- inferred: tuple[int, str | None]

-- PostgreSQL :param style
SELECT id::INTEGER, name::TEXT FROM users WHERE id = :user_id AND active = :active
-- inferred: tuple[int, str]
```

## Postfix ISNULL and NOTNULL

`x ISNULL` is `x IS NULL`, and `x NOTNULL` is `x IS NOT NULL`. `isnull` after `AS` is a column alias.

```sql
SELECT (name ISNULL)::BOOLEAN, (name NOTNULL)::BOOLEAN, (tags::TEXT[] ISNULL)::BOOLEAN FROM users WHERE (email ISNULL OR id = 1)
-- inferred: tuple[bool, bool, bool]

SELECT (name IS NULL)::BOOLEAN AS isnull FROM users
-- inferred: tuple[bool]
```

## The TABLE command

`TABLE name` is `SELECT * FROM name`, wherever a query can start: alone, after a `WITH`
or a set operator, and in parentheses.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE tags (id INTEGER PRIMARY KEY, label TEXT);
```

```sql
TABLE tags ORDER BY id LIMIT 1
-- inferred: tuple[int, str | None]

WITH named AS (SELECT * FROM tags WHERE label IS NOT NULL) TABLE named
-- inferred: tuple[int, str]

SELECT t.label FROM (TABLE tags) t
-- inferred: tuple[str | None]

SELECT id, label FROM tags UNION TABLE tags
-- inferred: tuple[int, str | None]

-- `TABLE` in a string literal or a comment is text.
SELECT 'a (TABLE tags' AS t, 'FOR NO KEY UPDATE' AS u /* (TABLE tags) */
-- inferred: tuple[typing.Literal['a (TABLE tags'], typing.Literal['FOR NO KEY UPDATE']]
```

### MySQL

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

```sql
TABLE tags
-- inferred: tuple[int, str | None]
```
