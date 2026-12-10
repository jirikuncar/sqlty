# Schema columns through CTEs and derived tables

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email VARCHAR(255),
    created_at TIMESTAMP DEFAULT NOW()
);

CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL REFERENCES users(id),
    total NUMERIC(10, 2) NOT NULL,
    status TEXT DEFAULT 'pending',
    created_at TIMESTAMP DEFAULT NOW()
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## CTEs and derived tables

```sql
-- A CTE exposes its columns, with their nullability, to the query that reads it.
WITH recent AS (SELECT id, name FROM users)
SELECT id, name FROM recent
-- inferred: tuple[int, str]

-- Later CTEs see earlier ones:
WITH a AS (SELECT id, email FROM users), b AS (SELECT email FROM a)
SELECT email FROM b
-- inferred: tuple[str | None]

-- A column alias list renames the columns, and a star expands over them:
WITH r(uid, label) AS (SELECT id, name FROM users)
SELECT label, uid FROM r
-- inferred: tuple[str, int]

WITH r AS (SELECT id, created_at FROM users)
SELECT * FROM r
-- inferred: tuple[int, datetime.datetime | None]

-- A recursive CTE uses the non-recursive term:
WITH RECURSIVE t AS (
    SELECT id, name FROM users
    UNION ALL
    SELECT id, name FROM t
)
SELECT id, name FROM t
-- inferred: tuple[int, str]

-- A writable CTE exposes its `RETURNING` columns:
WITH new_user AS (
    INSERT INTO users (name, email) VALUES ('Alice', 'alice@example.com')
    RETURNING id, name, email
)
SELECT id, name, email FROM new_user
-- inferred: tuple[int, str, str]

-- A CTE shadows a schema table of the same name:
WITH users AS (SELECT 1 AS other)
SELECT other FROM users
-- inferred: tuple[int]

-- Derived tables
-- A derived table exposes its columns like a CTE, with an alias list or a star.
SELECT t.id, t.name FROM (SELECT id, name FROM users) AS t
-- inferred: tuple[int, str]

SELECT x, y FROM (SELECT id, name FROM users) AS t(x, y)
-- inferred: tuple[int, str]

SELECT t.* FROM (SELECT name, created_at FROM users) AS t
-- inferred: tuple[str, datetime.datetime | None]

-- A `LATERAL` subquery sees the rows before it:
SELECT u.id, o.status
FROM users u
JOIN LATERAL (SELECT status FROM orders WHERE user_id = u.id LIMIT 1) o ON true
-- inferred: tuple[int, str | None]
```

## Aliased joins

A parenthesized join with an alias reads like a derived table: its columns are the join's
columns, an alias list renames them, and `USING` merges the joined column.

```sql
SELECT j.* FROM (users u JOIN orders o ON o.user_id = u.id) AS j(uid, name)
-- inferred: tuple[int, str, str | None, datetime.datetime | None, int, int, decimal.Decimal, str | None, datetime.datetime | None]

SELECT uid, label, total FROM (users JOIN orders ON orders.user_id = users.id) AS j(uid, label, email, created, oid, owner, total)
-- inferred: tuple[int, str, decimal.Decimal]

SELECT * FROM (users u LEFT JOIN orders o ON o.user_id = u.id) AS j
-- inferred: tuple[int, str, str | None, datetime.datetime | None, int | None, int | None, decimal.Decimal | None, str | None, datetime.datetime | None]

SELECT * FROM (users JOIN orders USING (id)) AS j
-- inferred: tuple[int, str, str | None, datetime.datetime | None, int, decimal.Decimal, str | None, datetime.datetime | None]

-- A LATERAL item inside the join sees the FROM items before it:
SELECT j.name FROM users u, (orders o JOIN LATERAL (SELECT u.name) x ON true) AS j
-- inferred: tuple[str]

-- Without an alias, the parenthesized join stays a join:
SELECT u.name FROM users u JOIN (orders JOIN users v ON v.id = orders.user_id) USING (id)
-- inferred: tuple[str]
```
