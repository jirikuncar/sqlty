# Name resolution

## A user table named like a system catalog

A table the schema defines always resolves, whatever its name starts with.

`schema.sql`:

```sql
CREATE TABLE pg_orders (id INT, total INT);
```

### postgres

```sql
SELECT id, total FROM pg_orders
-- inferred: tuple[int | None, int | None]
```

### mysql

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT id, total FROM pg_orders
-- inferred: tuple[int | None, int | None]
```

### sqlite

```toml
[tool.sqlty]
dialect = "sqlite"
```

```sql
SELECT id, total FROM pg_orders
-- inferred: tuple[int | None, int | None]
```

## Outer columns in subqueries

A subquery reads the columns of the query around it, so they are typed. This
holds with no lint rule enabled.

`schema.sql`:

```sql
CREATE TABLE a (id INTEGER, n INTEGER, label TEXT);
CREATE TABLE b (id INTEGER, a_id INTEGER, total NUMERIC(10, 2));
```

Unqualified:

```sql
SELECT (SELECT n) FROM a
-- inferred: tuple[int | None]

-- Aliased:
SELECT (SELECT x.n + 1) FROM a x
-- inferred: tuple[int | None]

-- Correlated:
SELECT (SELECT max(b.total) FROM b WHERE b.a_id = a.id) FROM a
-- inferred: tuple[decimal.Decimal | None]

-- The inner table shadows the outer one:
SELECT (SELECT b.id FROM b WHERE b.a_id = a.id) FROM a
-- inferred: tuple[int | None]

-- With `LATERAL`:
SELECT l.m FROM a, LATERAL (SELECT a.n * 2 AS m) l
-- inferred: tuple[int | None]

SELECT l.label FROM a x CROSS JOIN LATERAL (SELECT x.label) l
-- inferred: tuple[str | None]

-- A CTE inside the subquery does not rename a table outside it:
SELECT (WITH a AS (SELECT 'x' AS n) SELECT o.n FROM a LIMIT 1) FROM a AS o
-- inferred: tuple[int | None]

SELECT l.* FROM a AS o, LATERAL (WITH a AS (SELECT 'x' AS n) SELECT o.* FROM a) l
-- inferred: tuple[int | None, int | None, str | None]

-- The target of a write is a table, never a CTE:
WITH a AS (SELECT 1 AS k) DELETE FROM a RETURNING *
-- inferred: tuple[int | None, int | None, str | None]

WITH a AS (SELECT 1 AS k) UPDATE a SET n = 1 RETURNING a.*
-- inferred: tuple[int | None, int, str | None]
```
