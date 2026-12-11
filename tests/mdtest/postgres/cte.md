# PostgreSQL Common Table Expressions (CTEs)

A CTE is read like a table, whether it is plain, recursive or writable.

```toml
[tool.sqlty]
dialect = "postgres"
```

## CTEs

The columns of a CTE come from its query, so a nullable column stays nullable through the chain, and
a column the `LEFT JOIN` null-extends or a `COALESCE` rescues follows the outer query.

`schema.sql`:

```sql
CREATE TABLE users (
    id SERIAL PRIMARY KEY,
    name TEXT NOT NULL,
    email TEXT,
    active BOOLEAN NOT NULL,
    last_login TIMESTAMPTZ
);
CREATE TABLE orders (id SERIAL PRIMARY KEY, user_id INTEGER NOT NULL);
CREATE TABLE categories (id SERIAL PRIMARY KEY, name TEXT NOT NULL, parent_id INTEGER);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

```sql
-- A CTE is read like a table, and several can be chained.
WITH active_users AS (
    SELECT id, name, email FROM users WHERE active = true
)
SELECT id, name, email FROM active_users
-- inferred: tuple[int, str, str | None]

WITH active_users AS (
    SELECT id, name, email FROM users WHERE active = true AND email IS NOT NULL
)
SELECT id, name, email FROM active_users
-- inferred: tuple[int, str, str]

WITH
    active_users AS (
        SELECT id, name FROM users WHERE active = true
    ),
    user_orders AS (
        SELECT user_id, COUNT(*) as order_count
        FROM orders
        GROUP BY user_id
    )
SELECT
    u.id,
    u.name,
    COALESCE(o.order_count, 0)
FROM active_users u
LEFT JOIN user_orders o ON u.id = o.user_id
-- inferred: tuple[int, str, int]

-- WITH RECURSIVE
-- A tree traversal, and a counter that generates a series.
WITH RECURSIVE category_tree AS (
    SELECT id, name, parent_id, 0 as depth
    FROM categories
    WHERE parent_id IS NULL

    UNION ALL

    SELECT c.id, c.name, c.parent_id, ct.depth + 1
    FROM categories c
    JOIN category_tree ct ON c.parent_id = ct.id
)
SELECT id, name, parent_id, depth
FROM category_tree
ORDER BY depth, name
-- inferred: tuple[int, str, int | None, int]

WITH RECURSIVE counter AS (
    SELECT 1 as n
    UNION ALL
    SELECT n + 1 FROM counter WHERE n < 100
)
SELECT n FROM counter
-- inferred: tuple[int]

-- Writable CTEs
-- A CTE can be an `INSERT` or `DELETE ... RETURNING`.
WITH new_user AS (
    INSERT INTO users (name, email)
    VALUES ('Alice', 'alice@example.com')
    RETURNING id, name, email
)
SELECT id, name, email FROM new_user
-- inferred: tuple[int, str, str]

WITH deleted_users AS (
    DELETE FROM users
    WHERE last_login < NOW() - INTERVAL '2 years'
    RETURNING id, name, email
)
SELECT id, name, email FROM deleted_users
-- inferred: tuple[int, str, str | None]
```

## A CTE nested in a set operation branch

A recursive CTE inside another, or a CTE whose `VALUES` branch is united with a
`SELECT`, read from a branch of a set operation, unites the branch types once: the
value set of `VALUES (1)` does not survive into the `int` the union gives.

```sql
WITH RECURSIVE t(j) AS (
    WITH RECURSIVE s(i) AS (
        VALUES (1)
        UNION ALL
        SELECT i + 1 FROM s WHERE i < 10
    )
    SELECT i FROM s
    UNION ALL
    SELECT j + 1 FROM t WHERE j < 10
)
SELECT * FROM t
-- columns: j: int (INT)
```

```sql
SELECT 1 AS n UNION ALL (WITH s(i) AS (VALUES (1) UNION ALL SELECT 2) SELECT i FROM s)
-- columns: n: int (None)
```
