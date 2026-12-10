# PostgreSQL Advanced Queries

Window functions, set operations and a CTE keep the nullability of the columns that flow through
them: the rank is never NULL, a window over a nullable column can be, a set operation is nullable when
either branch is, and the optional side of a join stays optional through a CTE.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, name TEXT NOT NULL, email TEXT, created_at TIMESTAMPTZ NOT NULL, active BOOLEAN NOT NULL);
CREATE TABLE admins (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL);
CREATE TABLE archived_users (id INTEGER NOT NULL, email TEXT);
CREATE TABLE scores (id INTEGER NOT NULL, score DOUBLE PRECISION);
CREATE TABLE posts (user_id INTEGER NOT NULL, post_id INTEGER NOT NULL, created_at TIMESTAMPTZ NOT NULL);
CREATE TABLE transactions (id INTEGER NOT NULL, amount DOUBLE PRECISION, created_at TIMESTAMPTZ NOT NULL);
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL, total NUMERIC(10, 2), created_at TIMESTAMPTZ NOT NULL);
CREATE TABLE premium_users (user_id INTEGER NOT NULL);
CREATE TABLE banned_users (user_id INTEGER NOT NULL);
```

## Window functions and LATERAL

```sql
SELECT id, name, email, ROW_NUMBER() OVER (ORDER BY created_at) FROM users
-- inferred: tuple[int, str, str | None, int]

-- RANK and DENSE_RANK are never NULL, the column they order by can be.
SELECT id, score, RANK() OVER (ORDER BY score DESC), DENSE_RANK() OVER (ORDER BY score DESC) FROM scores
-- inferred: tuple[int, float | None, int, int]

SELECT user_id, post_id, ROW_NUMBER() OVER (PARTITION BY user_id ORDER BY created_at) FROM posts
-- inferred: tuple[int, int, int]

-- A running total over a nullable column is nullable.
SELECT id, amount, SUM(amount) OVER (ORDER BY created_at) FROM transactions
-- inferred: tuple[int, float | None, float | None]

-- A LATERAL subquery that reads the outer row exposes its own columns.
SELECT u.id, u.name, recent.total, recent.created_at
FROM users u
CROSS JOIN LATERAL (
    SELECT total, created_at
    FROM orders
    WHERE user_id = u.id
    ORDER BY created_at DESC
    LIMIT 1
) recent
-- inferred: tuple[int, str, decimal.Decimal | None, datetime.datetime]
```

## Set operations

```sql
-- UNION is nullable where either branch is.
SELECT id, name, email, 'user' AS type FROM users
UNION
SELECT id, name, email, 'admin' AS type FROM admins
-- inferred: tuple[int, str, str | None, typing.Literal['user', 'admin']]

SELECT id, email FROM admins
UNION ALL
SELECT id, email FROM archived_users
-- inferred: tuple[int, str | None]

SELECT id, email FROM admins
UNION ALL
SELECT id, email FROM admins
-- inferred: tuple[int, str]

-- INTERSECT is nullable only when both branches are, EXCEPT follows its left side.
SELECT user_id FROM orders WHERE total > 100
INTERSECT
SELECT user_id FROM premium_users
-- inferred: tuple[int]

SELECT email FROM admins INTERSECT SELECT email FROM users
-- inferred: tuple[str]

SELECT id FROM users
EXCEPT
SELECT user_id FROM banned_users
-- inferred: tuple[int]

SELECT email FROM users EXCEPT SELECT email FROM admins
-- inferred: tuple[str | None]
```

## A CTE read through an outer join

The columns a CTE computes keep their nullability, and the `LEFT JOIN` makes the whole CTE optional.

```sql
WITH user_stats AS (
    SELECT user_id, COUNT(*) AS order_count, SUM(total) AS total_spent, MAX(created_at) AS last_order
    FROM orders
    GROUP BY user_id
)
SELECT
    u.id,
    u.name,
    u.email,
    COALESCE(s.order_count, 0),
    COALESCE(s.total_spent, 0.0),
    s.order_count,
    s.last_order,
    u.active
FROM users u
LEFT JOIN user_stats s ON u.id = s.user_id
ORDER BY s.total_spent DESC NULLS LAST
-- inferred: tuple[int, str, str | None, int, decimal.Decimal, int | None, datetime.datetime | None, bool]

-- An inner join keeps what the CTE computes.
WITH user_stats AS (
    SELECT user_id, COUNT(*) AS order_count, MAX(created_at) AS last_order, SUM(total) AS total_spent
    FROM orders
    GROUP BY user_id
)
SELECT u.id, s.order_count, s.last_order, s.total_spent
FROM users u
JOIN user_stats s ON u.id = s.user_id
-- inferred: tuple[int, int, datetime.datetime, decimal.Decimal | None]
```

## ARRAY of a subquery, GROUPING, COLLATE and OVERLAY

`ARRAY(SELECT ...)` is an array of the subquery's column, empty rather than
NULL over no rows. `GROUPING` is a non-null `int`, `COLLATE` keeps its
operand's type, and `OVERLAY` is text.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, nick TEXT, tags TEXT[]);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

```sql
SELECT ARRAY(SELECT id FROM users) AS ids, ARRAY(SELECT 'x') AS xs
-- columns: ids: list[int] (ARRAY<INT>)
-- columns: xs: list[str] (ARRAY<TEXT>)

SELECT nick, GROUPING(nick) AS g, count(*) AS n FROM users GROUP BY ROLLUP(nick)
-- columns: nick: str | None (TEXT)
-- columns: g: int (INT)
-- columns: n: int (BIGINT)

SELECT name COLLATE "C", nick COLLATE "C" AS n FROM users
-- columns: name: str (TEXT)
-- columns: n: str | None (TEXT)

SELECT OVERLAY(name PLACING 'x' FROM 1 FOR 2) AS a, OVERLAY(name PLACING nick FROM 1) AS b FROM users
-- columns: a: str (TEXT)
-- columns: b: str | None (TEXT)
```
