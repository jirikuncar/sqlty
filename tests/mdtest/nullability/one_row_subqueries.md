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
CREATE TABLE w (id INT PRIMARY KEY, c INT NOT NULL);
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

-- A set-returning function anywhere in the select list, or in `ORDER BY`, can remove the row.
WITH s AS (SELECT ARRAY[generate_series(1, 0)] AS n) SELECT (SELECT n FROM s)
-- inferred: tuple[list[int] | None]

WITH s AS (SELECT generate_series(1, 0) IS NULL AS n) SELECT (SELECT n FROM s)
-- inferred: tuple[bool | None]

WITH s AS (SELECT trim(regexp_split_to_table('a', 'b')) AS n) SELECT (SELECT n FROM s WHERE n = '')
-- inferred: tuple[str | None]

WITH s AS (SELECT 1 AS n ORDER BY generate_series(1, 0)) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]

-- An aggregate over the outer query's columns belongs to the outer query.
SELECT (SELECT n FROM (SELECT coalesce(max(p.id), 0) AS n FROM t WHERE false) AS q) FROM t AS p
-- inferred: tuple[int | None]

SELECT (SELECT n FROM (SELECT coalesce(max(t.id), 0) AS n FROM t WHERE false) AS q) FROM t AS p
-- inferred: tuple[int]

SELECT (SELECT n FROM (SELECT coalesce(max(c), 0) AS n FROM t WHERE false) AS q) FROM w
-- inferred: tuple[int | None]

SELECT (SELECT n FROM (SELECT coalesce(max(a), 0) AS n FROM t WHERE false) AS q) FROM w
-- inferred: tuple[int]

SELECT (SELECT n FROM (SELECT count(w) AS n FROM t WHERE false) AS q) FROM w
-- inferred: tuple[int | None]

SELECT (SELECT n FROM (SELECT count(t) AS n FROM t WHERE false) AS q) FROM w
-- inferred: tuple[int]

SELECT (SELECT n FROM (SELECT coalesce(max(w.c), 0) AS n FROM generate_series(1, 0) AS g) AS q) FROM w
-- inferred: tuple[int | None]

SELECT (SELECT n FROM (SELECT coalesce(max(g), 0) AS n FROM generate_series(1, 0) AS g) AS q) FROM w
-- inferred: tuple[int]

WITH s AS (SELECT 1 AS n WINDOW w AS (ORDER BY generate_series(1, 0))) SELECT (SELECT n FROM s)
-- inferred: tuple[int | None]

-- One group of every row is there without rows, too.
SELECT (SELECT count(*) FROM t GROUP BY ())
-- inferred: tuple[int]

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
