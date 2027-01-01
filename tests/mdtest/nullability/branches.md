# The branches of `CASE`, `IF` and `NVL2`

`IF(a, b, c)`, SQLite's `IIF`, MariaDB's `NVL2` and `CASE` share one shape: each result is read
under what its condition proves, and the last one under what the conditions before it leave.

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

`schema.sql`:

```sql
CREATE TABLE t (id INT NOT NULL, n INT, s VARCHAR(5), e ENUM('a','b') NOT NULL, b BOOLEAN);
```

```sql
SELECT IF(n IS NULL, 0, n) AS a, IF(s IS NOT NULL, s, 'x') AS b, IF(n > 1, n, 0) AS c, IF(n, n, 0) AS d, IF(b, b, 1) AS e, IF(e = 'a', e, 'z') AS f, IF(id > 1, n, 0) AS g, CASE e WHEN 'a' THEN e ELSE 'q' END AS h FROM t
-- columns: a: int (INT)
-- columns: b: str (VARCHAR(5))
-- columns: c: int (INT)
-- columns: d: int (INT)
-- columns: e: int (INT)
-- columns: f: typing.Literal['a', 'b', 'z'] (ENUM('a', 'b'))
-- columns: g: int | None (INT)
-- columns: h: typing.Literal['a', 'b', 'q'] (ENUM('a', 'b'))
SELECT IF(id > ?, ?, n) AS a, IF(id, ?, s) AS b FROM t
-- params: 1: int (INT)
-- params: 2: int (INT)
-- params: 3: str (VARCHAR(5))
```

## SQLite

Without a last argument the result is NULL where no condition holds.

```toml
[tool.sqlty]
dialect = "sqlite"
```

`schema.sql`:

```sql
CREATE TABLE t (id INTEGER NOT NULL, n INTEGER, s TEXT);
```

```sql
SELECT IIF(n IS NULL, 0, n) AS a, IIF(id > 1, 2) AS b, IIF(id = 1, 'a', id = 2, 'b', 'c') AS c, IIF(id = 1, 'a', n IS NOT NULL, n, 'c') AS d, IIF(id = 1, 'a', id = 2, 'b') AS e FROM t
-- columns: a: int (INT)
-- columns: b: typing.Literal[2] | None (INT)
-- columns: c: typing.Literal['a', 'b', 'c'] (None)
-- columns: d: str | int (None)
-- columns: e: typing.Literal['a', 'b'] | None (None)
```

## MariaDB

`NVL2(a, b, c)` is `b` where `a` is not NULL.

```toml
[tool.sqlty]
dialect = "mariadb"
```

`schema.sql`:

```sql
CREATE TABLE t (id INT NOT NULL, n INT, s VARCHAR(5));
```

```sql
SELECT NVL2(n, n, 0) AS a, NVL2(n, 1, n) AS b, NVL2(s, n, 2) AS c, NVL(n, 0) AS d, NVL2(id, n, 1) AS e FROM t
-- columns: a: int (INT)
-- columns: b: int | None (INT)
-- columns: c: int | None (INT)
-- columns: d: int (INT)
-- columns: e: int | None (INT)
```

## PostgreSQL

```toml
[tool.sqlty]
dialect = "postgres"
```

`schema.sql`:

```sql
CREATE TABLE t (id INT NOT NULL, n INT);
```

```sql
SELECT CASE WHEN n IS NULL THEN 0 ELSE n END AS a, CASE id WHEN 1 THEN n END AS b, CASE WHEN id > 1 THEN $1 ELSE n END AS c FROM t
-- columns: a: int (INT)
-- columns: b: int | None (INT)
-- columns: c: int | None (INT)
-- rules: a: common.conditional.case / common.conditional.case
-- rules: b: common.conditional.case / common.conditional.case
-- rules: c: common.conditional.case / common.conditional.case
-- params: 1: int (INT)
```
