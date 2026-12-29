# Nullability: subqueries that always return a row

A scalar subquery without a row is NULL. One that always has a row is NULL only when its
column is.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (id INT PRIMARY KEY, a INT NOT NULL, b INT);
```

## A row from a CTE or a derived table

```sql
WITH s AS (SELECT count(*) AS n FROM t) SELECT (SELECT n FROM s)
-- inferred: tuple[int]

WITH s AS (SELECT coalesce(max(a) + 1, 0) AS n FROM t) SELECT (SELECT s.n FROM s) FROM t
-- inferred: tuple[int]

WITH s AS (SELECT 1 AS n) SELECT (SELECT n FROM s)
-- inferred: tuple[int]

WITH s AS (SELECT 1 AS n), r AS (SELECT n + 1 AS n FROM s) SELECT (SELECT q.n FROM r AS q)
-- inferred: tuple[int]

SELECT (SELECT n FROM (SELECT count(*) AS n FROM t) AS s)
-- inferred: tuple[int]

-- The row is there, its column can still be NULL.
WITH s AS (SELECT max(a) AS n FROM t) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]
```

## Queries that can have no row

```sql
WITH s AS (SELECT a AS n FROM t) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]

WITH s AS (SELECT 1 AS n WHERE false) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]

WITH s AS (SELECT count(*) AS n FROM t GROUP BY a) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]

WITH s AS (SELECT count(*) AS n FROM t GROUP BY GROUPING SETS ((a), (b))) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]

WITH s AS (SELECT count(*) AS n FROM t HAVING count(*) > 5) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]

WITH s AS (SELECT count(*) AS n FROM t LIMIT 0) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]

WITH s AS (SELECT count(*) AS n FROM t OFFSET 1) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]

WITH s AS (SELECT count(*) AS n FROM t FETCH FIRST 0 ROWS ONLY) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]

WITH s AS (SELECT generate_series(1, 0) AS n) SELECT (SELECT n FROM s), (SELECT generate_series(1, 0))
-- inferred: tuple[int | None, int | None]

WITH s AS (SELECT count(*) AS n FROM t) SELECT (SELECT n FROM s WHERE n > 5)
-- inferred: tuple[int | None]

WITH s AS (SELECT count(*) AS n FROM t) SELECT (SELECT s.n FROM s JOIN t ON t.id = s.n)
-- inferred: tuple[int | None]

-- The nearest `s` is the one read.
WITH s AS (SELECT 1 AS n) SELECT (WITH s AS (SELECT a AS n FROM t) SELECT n FROM s)
-- inferred: tuple[int | None]

WITH s AS (SELECT 1 AS n) SELECT (SELECT n FROM (WITH s AS (SELECT a AS n FROM t) SELECT n FROM s) AS q)
-- inferred: tuple[int | None]
```

## Other databases

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "sqlite"
```

```sql
WITH s AS (SELECT count(*) AS n FROM t) SELECT (SELECT n FROM s)
-- inferred: tuple[int]

WITH s AS (SELECT a AS n FROM t) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]
```
