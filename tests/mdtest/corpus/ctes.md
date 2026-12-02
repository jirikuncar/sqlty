# Corpus: common table expressions

A CTE's columns have the types and nullability of its query. A recursive CTE's column is
nullable when the anchor or any recursive step can produce NULL there.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY);
CREATE TABLE tickers (
    symbol TEXT NOT NULL,
    ts BIGINT NOT NULL,
    price NUMERIC NOT NULL,
    PRIMARY KEY (symbol, ts)
);
CREATE TABLE clients (id TEXT PRIMARY KEY, name TEXT NOT NULL, parent_id TEXT REFERENCES clients(id));
CREATE TABLE a (id INTEGER PRIMARY KEY, name TEXT NOT NULL DEFAULT '');
CREATE TABLE b (a_id INTEGER NOT NULL, b_id INTEGER NOT NULL, PRIMARY KEY (a_id, b_id));
```

## Plain CTEs

```sql
-- The CTE name qualifies its own columns, and a parameter compared with one takes its type.
WITH user_ids AS (SELECT id FROM users)
SELECT * FROM user_ids WHERE user_ids.id = $1
-- inferred: tuple[int]
-- params: 1: int (INT)

-- Each group's array is non-null inside the CTE, but the LEFT JOIN null-extends it.
WITH subquery AS (
    SELECT a_id, array_agg(b_id) AS list FROM b GROUP BY a_id
)
SELECT subquery.list
FROM a
LEFT JOIN subquery ON subquery.a_id = a.id
-- inferred: tuple[list[int] | None]
```

## Recursive CTEs

Both terms of a recursive CTE produce only NOT NULL columns here, so the result does too.

```sql
-- `CROSS JOIN LATERAL` never null-extends, and `TABLE cte` is `SELECT * FROM cte`.
WITH RECURSIVE cte AS (
    (SELECT * FROM tickers ORDER BY symbol, ts DESC LIMIT 1)
    UNION ALL
    SELECT l.*
    FROM cte c
    CROSS JOIN LATERAL (
        SELECT * FROM tickers t
        WHERE t.symbol > c.symbol
        ORDER BY t.symbol, t.ts DESC
        LIMIT 1
    ) l
)
TABLE cte ORDER BY symbol
-- inferred: tuple[str, int, decimal.Decimal]

-- A walk over a primary key keeps it non-null, with `UNION ALL` or `UNION` and through `SELECT *`.
WITH RECURSIVE client_tree AS (
    SELECT id FROM clients WHERE id = $1
    UNION ALL
    SELECT c.id FROM clients c JOIN client_tree ct ON c.parent_id = ct.id
)
SELECT id FROM client_tree
-- inferred: tuple[str]

WITH RECURSIVE ancestors AS (
    SELECT id FROM clients WHERE id = $1
    UNION
    SELECT child.id FROM clients child JOIN ancestors a ON a.id = child.parent_id
)
SELECT * FROM ancestors
-- inferred: tuple[str]
```

A parameter in a CTE's query is typed against the CTE's own columns, so in a recursive
term it takes the type the anchor gives the column, as PostgreSQL types it.

```sql
WITH RECURSIVE r(n, path) AS (
    SELECT 1, 'a'::text
    UNION ALL
    SELECT n + 1, path || $1 FROM r WHERE n < 10
)
SELECT * FROM r
-- params: 1: str (TEXT)

WITH RECURSIVE d(day) AS (
    SELECT $1::date
    UNION ALL
    SELECT day + 1 FROM d WHERE day < $2
)
SELECT day FROM d
-- params: 1: datetime.date (DATE)
-- params: 2: datetime.date (DATE)

WITH RECURSIVE t AS (
    SELECT symbol, price FROM tickers WHERE symbol = $1
    UNION ALL
    SELECT k.symbol, k.price FROM tickers k JOIN t ON k.symbol > t.symbol WHERE t.price < $2
)
SELECT symbol FROM t
-- params: 1: str (TEXT)
-- params: 2: decimal.Decimal (DECIMAL)
```
