# Inference Contract

`infer_type` returns the row type of a query as `tuple[...]`, or `None` when the type is unknown.

## Empty and invalid input

Input that does not parse, or is empty, has no type.

```sql
not valid sql at all {{{}}
-- inferred: None
```

```sql

-- inferred: None
```

## A literal cast

```sql
SELECT 1::INTEGER
-- inferred: tuple[int]
```

## Statements with RETURNING

`RETURNING` gives the row type of a DML statement, also behind a CTE or inside one.

```sql
DELETE FROM t RETURNING id::INTEGER
-- inferred: tuple[int]

WITH x AS (SELECT 1) DELETE FROM t RETURNING id::INTEGER
-- inferred: tuple[int]

WITH x AS (SELECT 1) UPDATE t SET a = 1 RETURNING id::INTEGER
-- inferred: tuple[int]

WITH x AS (SELECT 1) INSERT INTO t SELECT * FROM x RETURNING id::INTEGER
-- inferred: tuple[int]

WITH n AS (INSERT INTO t VALUES (1) RETURNING id) SELECT id::INTEGER FROM n
-- inferred: tuple[int]
```

## Statements that return no row

A query that stores its rows or only contains a `SELECT` has no row type.

```sql
INSERT INTO t SELECT a::INTEGER FROM u
-- inferred: None

UPDATE t SET a = (SELECT b::INTEGER FROM u)
-- inferred: None

CREATE TABLE x AS SELECT a::INTEGER FROM t
-- inferred: None

SELECT a::INTEGER INTO x FROM t
-- inferred: None

SELECT a::INTEGER INTO TEMP x FROM t UNION SELECT 2
-- inferred: None

WITH c AS (SELECT 1 AS a) SELECT a::INTEGER INTO x FROM c
-- inferred: None
```

## Expression shapes

```sql
SELECT a::INTEGER FROM t UNION SELECT b FROM u UNION SELECT c FROM v
-- inferred: tuple[int]

SELECT EXISTS (SELECT 1), x NOT IN (SELECT 1) FROM t
-- inferred: tuple[bool, bool]

SELECT ts::DOUBLE PRECISION, tags::INT[] FROM t
-- inferred: tuple[float, list[int]]
```

## With a schema

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT, score NUMERIC(10,2));CREATE TABLE orders (oid INT4, user_id INT, placed TIMESTAMP WITH TIME ZONE);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

```sql
SELECT id, name FROM users
-- inferred: tuple[int | None, str | None]

SELECT o.*, u.name FROM users u JOIN orders o ON TRUE
-- inferred: tuple[int | None, int | None, datetime.datetime | None, str | None]

SELECT u.id, placed FROM users u JOIN orders o ON TRUE
-- inferred: tuple[int | None, datetime.datetime | None]

SELECT MAX(placed), AVG(oid) FROM orders
-- inferred: tuple[datetime.datetime | None, decimal.Decimal | None]

DELETE FROM users RETURNING *
-- inferred: tuple[int | None, str | None, decimal.Decimal | None]

DELETE FROM users RETURNING id, name
-- inferred: tuple[int | None, str | None]
```
