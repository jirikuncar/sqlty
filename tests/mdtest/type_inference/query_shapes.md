# Query shapes

Queries the analyzer reads rarely: the columns they return and the name rules `check` reports.

`entity-mismatch` is on; the rewrite rules are off, since the strings carry no wrapper:

```toml
[tool.sqlty.rules]
cross-join = "ignore"
entity-mismatch = "warn"
stale-rewrite = "ignore"
mysql-sql-marker = "ignore"
```

## Shapes (postgres)

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT);
CREATE VIEW v AS SELECT * FROM nope;
```

Columns:

```sql
WITH RECURSIVE r AS (TABLE t UNION ALL SELECT a, b FROM r) SELECT * FROM r
-- columns: a: int (INT)
-- columns: b: str | None (TEXT)

WITH RECURSIVE r(x, y) AS (SELECT 1, NULL::int UNION ALL SELECT y, x FROM r) SELECT * FROM r
-- columns: x: int | None (INT)
-- columns: y: int | None (INT)

WITH RECURSIVE r(x, y, z) AS (SELECT 1, 2, NULL::int UNION ALL SELECT z, x, y FROM r) SELECT * FROM r
-- columns: x: int | None (INT)
-- columns: y: int | None (INT)
-- columns: z: int | None (INT)

WITH RECURSIVE r AS (SELECT 1 AS n UNION SELECT 2 UNION ALL SELECT n + 1 FROM r WHERE n < 5) SELECT * FROM r
-- columns: n: int (INT)

WITH RECURSIVE r AS (SELECT 1 AS n UNION ALL TABLE r) SELECT * FROM r
-- columns: n: int (None)

(SELECT a FROM t) UNION SELECT 2
-- columns: a: int (INT)

SELECT (t).* FROM t
-- columns: a: int (INT)
-- columns: b: str | None (TEXT)

SELECT * FROM v
-- columns: *: None (None)

SELECT (NULL), a FROM t
-- columns: ?column?: None (None)
-- columns: a: int (INT)

SELECT * FROM (TABLE t) s
-- columns: a: int (INT)
-- columns: b: str | None (TEXT)

SELECT * FROM (VALUES (1)) s
-- columns: column1: typing.Literal[1] (None)

SELECT * FROM (WITH RECURSIVE r AS (TABLE t UNION ALL SELECT a, b FROM r) SELECT * FROM r) s
-- columns: a: int (INT)
-- columns: b: str | None (TEXT)

SELECT * FROM (WITH RECURSIVE r(x, y, z) AS (SELECT 1, 2, NULL::int UNION ALL SELECT z, x, y FROM r) SELECT * FROM r) s
-- columns: x: int | None (INT)
-- columns: y: int | None (INT)
-- columns: z: int | None (INT)

SELECT * FROM (SELECT a FROM t ORDER BY a) s ORDER BY a
-- columns: a: int (INT)

SELECT 1 AS a UNION (WITH c AS (SELECT 2 AS a) SELECT a FROM c)
-- columns: a: int (None)

SELECT a, b FROM t UNION TABLE t
-- columns: a: int (INT)
-- columns: b: str | None (TEXT)

SELECT foo(a).* FROM t
-- columns: *: None (None)

SELECT (t.a).* FROM t
-- columns: *: None (None)

SELECT * FROM t CROSS JOIN v
-- columns: *: None (None)

SELECT t.*, v.* FROM t, v
-- columns: a: int (INT)
-- columns: b: str | None (TEXT)
-- columns: *: None (None)

SELECT * FROM t, (SELECT * FROM v) s
-- columns: *: None (None)

WITH w AS (SELECT * FROM v) SELECT * FROM w
-- columns: *: None (None)

WITH w AS (DELETE FROM t) SELECT * FROM w
-- columns: *: None (None)

DELETE FROM v RETURNING *
-- columns: *: None (None)

SELECT * FROM t JOIN v USING (a)
-- columns: *: None (None)
```

Name rules:

```python
q1 = '--sql\nWITH RECURSIVE r AS (TABLE t UNION ALL SELECT a, b FROM r) SELECT * FROM r'
q2 = '--sql\nWITH RECURSIVE r(x, y) AS (SELECT 1, NULL::int UNION ALL SELECT y, x FROM r) SELECT * FROM r'
q3 = '--sql\nWITH RECURSIVE r(x, y, z) AS (SELECT 1, 2, NULL::int UNION ALL SELECT z, x, y FROM r) SELECT * FROM r'
q4 = '--sql\nWITH RECURSIVE r AS (SELECT 1 AS n UNION SELECT 2 UNION ALL SELECT n + 1 FROM r WHERE n < 5) SELECT * FROM r'
q5 = '--sql\nWITH RECURSIVE r AS (SELECT 1 AS n UNION ALL TABLE r) SELECT * FROM r'
q6 = '--sql\n(SELECT a FROM t) UNION SELECT 2'
q7 = '--sql\nSELECT (t).* FROM t'
# error: [unsupported-syntax] "`*` reads view `v`, whose columns are not typed"
q8 = '--sql\nSELECT * FROM v'
q9 = '--sql\nSELECT (NULL), a FROM t'
q10 = '--sql\nSELECT * FROM (TABLE t) s'
q11 = '--sql\nSELECT * FROM (VALUES (1)) s'
q12 = '--sql\nSELECT * FROM (WITH RECURSIVE r AS (TABLE t UNION ALL SELECT a, b FROM r) SELECT * FROM r) s'
q13 = '--sql\nSELECT * FROM (WITH RECURSIVE r(x, y, z) AS (SELECT 1, 2, NULL::int UNION ALL SELECT z, x, y FROM r) SELECT * FROM r) s'
q14 = '--sql\nSELECT * FROM (SELECT a FROM t ORDER BY a) s ORDER BY a'
q15 = '--sql\nSELECT 1 AS a UNION (WITH c AS (SELECT 2 AS a) SELECT a FROM c)'
q16 = '--sql\nSELECT a, b FROM t UNION TABLE t'
# error: [unknown-function] "function `foo` is not known to sqlty, so its result is untyped"
q17 = '--sql\nSELECT foo(a).* FROM t'
q18 = '--sql\nSELECT (t.a).* FROM t'
# error: [unsupported-syntax] "`*` reads view `v`, whose columns are not typed"
q19 = '--sql\nSELECT * FROM t CROSS JOIN v'
# error: [unsupported-syntax] "`*` reads view `v`, whose columns are not typed"
q20 = '--sql\nSELECT t.*, v.* FROM t, v'
# error: [unsupported-syntax] "`*` reads view `v`, whose columns are not typed"
q21 = '--sql\nSELECT * FROM t, (SELECT * FROM v) s'
# error: [unsupported-syntax] "`*` reads view `v`, whose columns are not typed"
q22 = '--sql\nWITH w AS (SELECT * FROM v) SELECT * FROM w'
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `t`: add a `WHERE`, or `WHERE true` to mean it"
q23 = '--sql\nWITH w AS (DELETE FROM t) SELECT * FROM w'
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `v`: add a `WHERE`, or `WHERE true` to mean it"
# error: [unsupported-syntax] "`*` reads view `v`, whose columns are not typed"
q24 = '--sql\nDELETE FROM v RETURNING *'
# error: [unsupported-syntax] "`*` reads view `v`, whose columns are not typed"
q25 = '--sql\nSELECT * FROM t JOIN v USING (a)'
```

## Shapes (mysql)

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT);
CREATE VIEW v AS SELECT * FROM nope;
```

Columns:

```sql
WITH RECURSIVE r AS (VALUES ROW(1) UNION ALL SELECT column_0 + 1 FROM r) SELECT * FROM r
-- columns: column_0: int (INT)
```

Name rules:

```python
# error:
q1 = '--sql\nWITH RECURSIVE r AS (VALUES ROW(1) UNION ALL SELECT column_0 + 1 FROM r) SELECT * FROM r'
```

## Shapes (sqlite)

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT);
CREATE VIEW v AS SELECT * FROM nope;
```

Columns:

```sql
WITH RECURSIVE r AS (VALUES (1) UNION ALL SELECT column1 + 1 FROM r) SELECT * FROM r
-- columns: column1: int (INT)
```

Name rules:

```python
# error:
q1 = '--sql\nWITH RECURSIVE r AS (VALUES (1) UNION ALL SELECT column1 + 1 FROM r) SELECT * FROM r'
```

## Shapes (duckdb)

```toml
[tool.sqlty]
dialect = "duckdb"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT);
CREATE VIEW v AS SELECT * FROM nope;
```

Columns:

```sql
SELECT a FROM t ORDER BY ALL
-- columns: a: int (INT)

SELECT * FROM (WITH RECURSIVE r AS (VALUES (1) UNION ALL SELECT col0 + 1 FROM r) SELECT * FROM r) s
-- columns: *: None (None)

SELECT 1 UNION VALUES (2)
-- columns: ?column?: int (None)

SELECT 1 AS a, NULL AS b UNION TABLE t
-- columns: a: int (None)
-- columns: b: None (None)

WITH RECURSIVE r AS (TABLE t UNION ALL SELECT a, b FROM r) SELECT * FROM r
-- columns: *: None (None)
```

Name rules:

```python
q1 = '--sql\nSELECT a FROM t ORDER BY ALL'
# error: [unsupported-syntax] "a VALUES list is not typed"
q2 = '--sql\nSELECT * FROM (WITH RECURSIVE r AS (VALUES (1) UNION ALL SELECT col0 + 1 FROM r) SELECT * FROM r) s'
# error: [unsupported-syntax] "a VALUES list is not typed"
q3 = '--sql\nSELECT 1 UNION VALUES (2)'
# error: [unsupported-syntax] "a TABLE query is not typed"
q4 = '--sql\nSELECT 1 AS a, NULL AS b UNION TABLE t'
# error: [unsupported-syntax] "a TABLE query is not typed"
q5 = '--sql\nWITH RECURSIVE r AS (TABLE t UNION ALL SELECT a, b FROM r) SELECT * FROM r'
```

## Shapes (databricks)

```toml
[tool.sqlty]
dialect = "databricks"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT);
CREATE VIEW v AS SELECT * FROM nope;
```

Columns:

```sql
SELECT stack(1, a, b) AS (x, y) FROM t
-- columns: x: None (None)
```

Name rules:

```python
# error: [unknown-function] "function `stack` is not known to sqlty, so its result is untyped"
q1 = '--sql\nSELECT stack(1, a, b) AS (x, y) FROM t'
```

## Shapes (bigquery)

```toml
[tool.sqlty]
dialect = "bigquery"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT);
CREATE VIEW v AS SELECT * FROM nope;
```

Columns:

```sql
SELECT STRUCT(1 AS x).* FROM t
-- columns: *: None (None)
```

Name rules:

```python
# error: [unsupported-syntax] "`<expression>.*` is not expanded"
q1 = '--sql\nSELECT STRUCT(1 AS x).* FROM t'
```

## Expressions (mysql)

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE f (i INT, tx TEXT, d DECIMAL(30, 2), dd DECIMAL(20), dn DECIMAL, dtm DATETIME, c INT CHECK (c IN (1, 2)));
CREATE TABLE m (ui INT UNSIGNED, ub BIGINT UNSIGNED, y YEAR, g GEOMETRY, dt DATE, bl BLOB, ud DECIMAL(10, 2) UNSIGNED, j JSON);
CREATE TABLE u (UserName TEXT);
```

Columns:

```sql
SELECT GREATEST(c, tx) AS x, GREATEST(i, tx) AS y, GREATEST(tx, i) AS z FROM f
-- columns: x: str | None (TEXT)
-- columns: y: str | None (TEXT)
-- columns: z: str | None (TEXT)

SELECT STR_TO_DATE(tx, 5) AS x FROM f
-- columns: x: None (None)

SELECT DATE_ADD(dtm, 5) AS x FROM f
-- columns: x: datetime.datetime | None (DATETIME)

SELECT FLOOR(d) AS x, FLOOR(dd) AS y, FLOOR(dn) AS z, FLOOR(NULL) AS w FROM f
-- columns: x: decimal.Decimal | None (DECIMAL(30, 2))
-- columns: y: decimal.Decimal | None (DECIMAL(20))
-- columns: z: int | None (BIGINT)
-- columns: w: None (None)

SELECT CONCAT(tx, i) AS x FROM f
-- columns: x: str | None (TEXT)

SELECT i + INTERVAL 1 DAY FROM f
-- columns: i + INTERVAL 1 DAY: None (None)

SELECT INTERVAL 1 DAY - dt FROM m
-- columns: INTERVAL 1 DAY - dt: None (None)

SELECT ud + 1, ud % 2, ud / 2, ud | 1 FROM m
-- columns: ud + 1: decimal.Decimal | None (DECIMAL)
-- columns: ud % 2: decimal.Decimal | None (DECIMAL)
-- columns: ud / 2: decimal.Decimal | None (DECIMAL)
-- columns: ud | 1: int | None (UBIGINT)

SELECT CAST(1 AS UNSIGNED) * 1.5 FROM m
-- columns: CAST(1 AS UNSIGNED) * 1.5: decimal.Decimal (DECIMAL)

SELECT -g, ~dt, -ui, -ud FROM m
-- columns: -g: bytes | None (GEOMETRY)
-- columns: ~dt: None (None)
-- columns: -ui: int | None (BIGINT)
-- columns: -ud: decimal.Decimal | None (UDECIMAL(10, 2))

SELECT CASE WHEN true THEN g ELSE 1 END FROM m
-- columns: CASE WHEN true THEN g ELSE 1 END: bytes | None (GEOMETRY)

SELECT CASE WHEN true THEN ui ELSE ub END FROM m
-- columns: CASE WHEN true THEN ui ELSE ub END: int | None (UBIGINT)

SELECT CASE WHEN true THEN i ELSE ub END FROM m, f
-- columns: CASE WHEN true THEN i ELSE ub END: decimal.Decimal | None (DECIMAL)

SELECT CASE WHEN true THEN ub ELSE i END FROM m, f
-- columns: CASE WHEN true THEN ub ELSE i END: decimal.Decimal | None (DECIMAL)

SELECT CASE WHEN true THEN y ELSE 1 END FROM m
-- columns: CASE WHEN true THEN y ELSE 1 END: int | None (YEAR)

SELECT CASE WHEN true THEN j ELSE bl END FROM m
-- columns: CASE WHEN true THEN j ELSE bl END: bytes | None (VARBINARY)

SELECT CASE WHEN true THEN j ELSE dt END FROM m
-- columns: CASE WHEN true THEN j ELSE dt END: str | None (TEXT)

SELECT !i, - tx FROM f
-- columns: !i: bool | None (BOOLEAN)
-- columns: - tx: float | None (DOUBLE)

SELECT Usernme FROM u
-- columns: Usernme: None (None)

SELECT 1e3, 18446744073709551615, 99999999999999999999
-- columns: 1e3: float (None)
-- columns: 18446744073709551615: int (None)
-- columns: 99999999999999999999: decimal.Decimal (None)

SELECT 'a'::ENUM('A', 'B')
-- columns: 'a'::ENUM('A', 'B'): str (ENUM('A', 'B'))

SELECT CAST(i AS a.b) FROM f
-- columns: CAST(i AS a.b): None (A.B)

SELECT * FROM JSON_TABLE('[]', '$[*]' COLUMNS (a INT PATH '$.a', NESTED PATH '$.b[*]' COLUMNS (b INT PATH '$', n FOR ORDINALITY))) AS jt
-- columns: a: int | None (INT)
-- columns: b: int | None (INT)
-- columns: n: int | None (INT)

SELECT * FROM JSON_TABLE('[]', '$[*]' COLUMNS (a INT PATH '$.a')) AS jt JOIN f ON true
-- columns: a: int | None (INT)
-- columns: i: int | None (INT)
-- columns: tx: str | None (TEXT)
-- columns: d: decimal.Decimal | None (DECIMAL(30, 2))
-- columns: dd: decimal.Decimal | None (DECIMAL(20))
-- columns: dn: decimal.Decimal | None (DECIMAL)
-- columns: dtm: datetime.datetime | None (DATETIME)
-- columns: c: int | None (INT)

SELECT db.lower('a') AS x
-- columns: x: None (None)

SELECT * FROM generate_series(1, 2)
-- columns: *: None (None)

SELECT usernme FROM u
-- columns: usernme: None (None)

SELECT ADDDATE(dt, 1) AS a, ADDDATE(dtm, 1) AS b, ADDDATE(ui, 1) AS c FROM f, m
-- columns: a: datetime.date | None (DATE)
-- columns: b: datetime.datetime | None (DATETIME)
-- columns: c: None (None)

SELECT unnest(j) FROM m
-- columns: unnest(j): None (None)

SELECT DATE_ADD(dtm) FROM f
-- columns: DATE_ADD(dtm): None (None)

SELECT FLOOR(d), CEIL(d), ROUND(d), TRUNCATE(d, 0) FROM f
-- columns: FLOOR(d): decimal.Decimal | None (DECIMAL(30, 2))
-- columns: CEIL(d): decimal.Decimal | None (DECIMAL(30, 2))
-- columns: ROUND(d): decimal.Decimal | None (DECIMAL(30, 2))
-- columns: TRUNCATE(d, 0): decimal.Decimal | None (DECIMAL(30, 2))

SELECT i / (2) FROM f
-- columns: i / (2): decimal.Decimal | None (DECIMAL)

SELECT i / '2' FROM f
-- columns: i / '2': float | None (DOUBLE)

SELECT COALESCE(y, ui) FROM m
-- columns: COALESCE(y, ui): int | None (INT)

SELECT COALESCE(i, CAST(1 AS SIGNED)) FROM f
-- columns: COALESCE(i, CAST(1 AS SIGNED)): int (BIGINT)

SELECT CASE WHEN TRUE THEN i ELSE y END FROM f, m
-- columns: CASE WHEN TRUE THEN i ELSE y END: int | None (INT)

SELECT UserNam FROM u
-- columns: UserNam: None (None)

SELECT MOD(i, (2)) FROM f
-- columns: MOD(i, (2)): int | None (INT)

WITH c AS (SELECT 1 AS UserName) SELECT UserNam FROM c
-- columns: UserNam: None (None)
```

Name rules:

```python
q1 = '--sql\nSELECT GREATEST(c, tx) AS x, GREATEST(i, tx) AS y, GREATEST(tx, i) AS z FROM f'
# error: [unsupported-syntax] "expression `STR_TO_DATE(tx, 5)` is not typed"
q2 = '--sql\nSELECT STR_TO_DATE(tx, 5) AS x FROM f'
q3 = '--sql\nSELECT DATE_ADD(dtm, 5) AS x FROM f'
# error: [unsupported-syntax] "expression `FLOOR(NULL)` is not typed"
q4 = '--sql\nSELECT FLOOR(d) AS x, FLOOR(dd) AS y, FLOOR(dn) AS z, FLOOR(NULL) AS w FROM f'
q5 = '--sql\nSELECT CONCAT(tx, i) AS x FROM f'
# error: [unsupported-syntax] "expression `i + INTERVAL 1 DAY` is not typed"
q6 = '--sql\nSELECT i + INTERVAL 1 DAY FROM f'
# error: [unsupported-syntax] "expression `INTERVAL 1 DAY - dt` is not typed"
q7 = '--sql\nSELECT INTERVAL 1 DAY - dt FROM m'
q8 = '--sql\nSELECT ud + 1, ud % 2, ud / 2, ud | 1 FROM m'
q9 = '--sql\nSELECT CAST(1 AS UNSIGNED) * 1.5 FROM m'
# error: [unsupported-syntax] "expression `~ dt` is not typed"
q10 = '--sql\nSELECT -g, ~dt, -ui, -ud FROM m'
q11 = '--sql\nSELECT CASE WHEN true THEN g ELSE 1 END FROM m'
q12 = '--sql\nSELECT CASE WHEN true THEN ui ELSE ub END FROM m'
q13 = '--sql\nSELECT CASE WHEN true THEN i ELSE ub END FROM m, f'
q14 = '--sql\nSELECT CASE WHEN true THEN ub ELSE i END FROM m, f'
q15 = '--sql\nSELECT CASE WHEN true THEN y ELSE 1 END FROM m'
q16 = '--sql\nSELECT CASE WHEN true THEN j ELSE bl END FROM m'
q17 = '--sql\nSELECT CASE WHEN true THEN j ELSE dt END FROM m'
q18 = '--sql\nSELECT !i, - tx FROM f'
# error: [unknown-column] "column `Usernme` does not exist in `u`; did you mean `UserName`?"
q19 = '--sql\nSELECT Usernme FROM u'
q20 = '--sql\nSELECT 1e3, 18446744073709551615, 99999999999999999999'
q21 = "--sql\nSELECT 'a'::ENUM('A', 'B')"
# error: [unknown-type] "type `a.b` has no Python type"
q22 = '--sql\nSELECT CAST(i AS a.b) FROM f'
q23 = "--sql\nSELECT * FROM JSON_TABLE('[]', '$[*]' COLUMNS (a INT PATH '$.a', NESTED PATH '$.b[*]' COLUMNS (b INT PATH '$', n FOR ORDINALITY))) AS jt"
q24 = "--sql\nSELECT * FROM JSON_TABLE('[]', '$[*]' COLUMNS (a INT PATH '$.a')) AS jt JOIN f ON true"
# error: [unknown-function] "function `db.lower` is not known to sqlty, so its result is untyped"
q25 = "--sql\nSELECT db.lower('a') AS x"
# error: [unknown-function] "table function `generate_series` is not known to sqlty"
# error: [unsupported-syntax] "`*` reads table function generate_series, which sqlty does not read the columns of"
q26 = '--sql\nSELECT * FROM generate_series(1, 2)'
# error: [unknown-column] "column `usernme` does not exist in `u`; did you mean `UserName`?"
q27 = '--sql\nSELECT usernme FROM u'
# error: [unsupported-syntax] "expression `ADDDATE(ui, 1)` is not typed"
q28 = '--sql\nSELECT ADDDATE(dt, 1) AS a, ADDDATE(dtm, 1) AS b, ADDDATE(ui, 1) AS c FROM f, m'
# error: [unknown-function] "function `unnest` is not known to sqlty, so its result is untyped"
q29 = '--sql\nSELECT unnest(j) FROM m'
# error: [unsupported-syntax] "expression `DATE_ADD(dtm)` is not typed"
q30 = '--sql\nSELECT DATE_ADD(dtm) FROM f'
q31 = '--sql\nSELECT FLOOR(d), CEIL(d), ROUND(d), TRUNCATE(d, 0) FROM f'
q32 = '--sql\nSELECT i / (2) FROM f'
q33 = "--sql\nSELECT i / '2' FROM f"
q34 = '--sql\nSELECT COALESCE(y, ui) FROM m'
q35 = '--sql\nSELECT COALESCE(i, CAST(1 AS SIGNED)) FROM f'
q36 = '--sql\nSELECT CASE WHEN TRUE THEN i ELSE y END FROM f, m'
# error: [unknown-column] "column `UserNam` does not exist in `u`; did you mean `UserName`?"
q37 = '--sql\nSELECT UserNam FROM u'
q38 = '--sql\nSELECT MOD(i, (2)) FROM f'
# error: [unknown-column] "column `UserNam` does not exist in `c`; did you mean `UserName`?"
q39 = '--sql\nWITH c AS (SELECT 1 AS UserName) SELECT UserNam FROM c'
```

## Expressions (sqlite)

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE f (i INT, tx TEXT, c INT CHECK (c IN (1, 2)));
```

Columns:

```sql
SELECT coalesce(c, tx) AS x, coalesce(i, tx) AS y FROM f
-- columns: x: int | str | None (None)
-- columns: y: int | str | None (None)

SELECT CASE WHEN 1 THEN i WHEN 2 THEN tx ELSE i END FROM f
-- columns: CASE WHEN 1 THEN i WHEN 2 THEN tx ELSE i END: int | str | None (None)

SELECT 1e3, 99999999999999999999
-- columns: 1e3: float (None)
-- columns: 99999999999999999999: int (None)

SELECT * FROM pragma_table_info('f')
-- columns: *: None (None)

SELECT 0xFFFFFFFFFFFFFFFFFF AS a, 0x10 AS b
-- columns: a: None (None)
-- columns: b: int (None)

SELECT LOCALTIME
-- columns: LOCALTIME: None (None)
```

Name rules:

```python
q1 = '--sql\nSELECT coalesce(c, tx) AS x, coalesce(i, tx) AS y FROM f'
q2 = '--sql\nSELECT CASE WHEN 1 THEN i WHEN 2 THEN tx ELSE i END FROM f'
q3 = '--sql\nSELECT 1e3, 99999999999999999999'
# error: [unsupported-syntax] "`*` reads table function pragma_table_info, which sqlty does not read the columns of"
q4 = "--sql\nSELECT * FROM pragma_table_info('f')"
# error: [rejected-query] "hex literal too big: 0xFFFFFFFFFFFFFFFFFF"
q5 = '--sql\nSELECT 0xFFFFFFFFFFFFFFFFFF AS a, 0x10 AS b'
# error: [unknown-function] "function `localtime` is not known to sqlty, so its result is untyped"
q6 = '--sql\nSELECT LOCALTIME'
```

## Expressions (postgres)

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE f (i INT, tx TEXT, iv INTERVAL, dt DATE, vb VARBIT, c INT CHECK (c IN (1, 2)));
CREATE TABLE p (id INT PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE c (id INT PRIMARY KEY, pid INT REFERENCES p (id), arr INT[]);
CREATE TABLE g (a INT, b INT, CHECK (num_nonnulls(a, b) >= 1));
CREATE TABLE vs (x INT CHECK (x IN (1, 2)), y INT CHECK (y IN (3, 4)));
CREATE VIEW bad AS SELECT * FROM nope;
CREATE TYPE mood AS ENUM ('a');
CREATE TABLE mt (m mood);
ALTER TYPE mood RENAME TO feeling;
DROP TYPE feeling;
CREATE TYPE pair AS (a INT, b TEXT);
CREATE TABLE pt (p pair);
ALTER TYPE pair RENAME TO duo;
CREATE TABLE gt (a INT, b INT GENERATED ALWAYS AS (a + 1) STORED, c INT GENERATED ALWAYS AS (gt.b + 1) STORED);
CREATE VIEW pv AS SELECT id FROM p;
CREATE FUNCTION fv() RETURNS SETOF pv AS $$ SELECT * FROM pv $$ LANGUAGE sql;
CREATE TABLE ut (a INT, b mystery);
CREATE VIEW v2 AS SELECT x.id FROM p x, c x;
CREATE TYPE pr AS (a INT);
CREATE TABLE ptt (q pr);
CREATE VIEW v3 AS TABLE p;
CREATE TABLE pk2 (x INT, y INT, PRIMARY KEY (x, y));
```

Columns:

```sql
SELECT RANGE_MERGE(i) AS x FROM f
-- columns: x: None (None)

SELECT STDDEV(iv) AS x FROM f
-- columns: x: datetime.timedelta | None (INTERVAL)

SELECT SQRT(tx) AS x FROM f
-- columns: x: None (None)

SELECT TIMEZONE('UTC', dt) AS x FROM f
-- columns: x: None (None)

SELECT DATE_TRUNC('day', tx) AS x FROM f
-- columns: x: None (None)

SELECT LTRIM(vb) AS x FROM f
-- columns: x: str | None (VARBIT)

SELECT RANDOM(1.5::float8, 2.5::float8) AS x FROM f
-- columns: x: None (None)

SELECT COALESCE(i, tx) AS x FROM f
-- columns: x: None (None)

SELECT COALESCE(c, tx) AS x FROM f
-- columns: x: None (None)

SELECT COALESCE(c, vb) AS x, CASE WHEN i > 0 THEN c ELSE vb END AS y FROM f
-- columns: x: int | None (INT)
-- columns: y: int | None (INT)

SELECT (SELECT 1) AS x FROM c LEFT JOIN p ON p.id = c.pid
-- columns: x: int (None)

SELECT p.name AS x FROM c LEFT JOIN p ON c.pid = c.id
-- columns: x: str | None (TEXT)

SELECT (SELECT DISTINCT p.name FROM p WHERE p.id = c.pid) AS x FROM c
-- columns: x: str | None (TEXT)

WITH w AS (SELECT * FROM p) SELECT (SELECT w.name FROM w WHERE w.id = c.pid) AS x FROM c
-- columns: x: str | None (TEXT)

SELECT (SELECT p.name FROM p WHERE p.id = p.id) AS x FROM c
-- columns: x: str | None (TEXT)

SELECT (SELECT p.name FROM p WHERE ((p.id) = c.pid)) AS x FROM c
-- columns: x: str | None (TEXT)

SELECT (SELECT p.name FROM p WHERE public.p.id = c.pid) AS x FROM c
-- columns: x: str | None (TEXT)

SELECT o.n AS x FROM c OUTER APPLY (SELECT count(*) AS n FROM p) o
-- columns: x: int (BIGINT)

SELECT o.n AS x FROM c LEFT JOIN (SELECT count(*) AS n FROM p) o ON (TRUE)
-- columns: x: int (BIGINT)

SELECT c.id / (1) AS x, c.id / 'a' AS y FROM c
-- columns: x: int (INT)
-- columns: y: None (None)

SELECT c.id + 1 AS x FROM c GROUP BY ROLLUP (c.id + 1)
-- columns: x: int | None (INT)

SELECT c.id AS x FROM c WHERE c.id = ANY ((ARRAY[1, 2]))
-- columns: x: int (INT)

SELECT c.id = ANY (c.arr) AS x, c.id = ANY ((ARRAY[1, 2])) AS y FROM c
-- columns: x: bool | None (BOOLEAN)
-- columns: y: bool (BOOLEAN)

SELECT c.id = ANY ((SELECT * FROM nope)) AS x FROM c
-- columns: x: bool (BOOLEAN)

SELECT sum(c.id) OVER w AS x FROM c WINDOW w AS (ORDER BY c.id)
-- columns: x: int | None (BIGINT)

SELECT NVL(a, b) AS x FROM g
-- columns: x: None (None)

SELECT |/ 4.0, @ -1, ~ 1, - i, + i FROM f
-- columns: ?column?: float (DOUBLE)
-- columns: ?column?: int (None)
-- columns: ?column?: int (None)
-- columns: ?column?: int | None (INT)
-- columns: ?column?: int | None (INT)

SELECT - iv, @ i FROM f
-- columns: ?column?: datetime.timedelta | None (INTERVAL)
-- columns: ?column?: int | None (INT)

SELECT i ! FROM f
-- columns: ?column?: None (None)

SELECT s FROM (SELECT 1) s
-- columns: s: None (None)

SELECT i FROM f WHERE c = 1
-- columns: i: int | None (INT)

SELECT y FROM vs WHERE x = 1
-- columns: y: typing.Literal[3, 4] | None (INT)

SELECT excluded.i FROM f
-- columns: i: None (None)

SELECT * FROM bad
-- columns: *: None (None)

SELECT bad.* FROM bad
-- columns: *: None (None)

SELECT * FROM bad, (SELECT * FROM nope) n
-- columns: *: None (None)

SELECT * FROM bad CROSS JOIN LATERAL f()
-- columns: *: None (None)

SELECT CAST(i AS a.b) FROM f
-- columns: i: None (A.B)

SELECT (p).name, (p).*, (p).nope FROM p
-- columns: name: str (TEXT)
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: nope: None (None)

SELECT CASE WHEN true THEN c ELSE i END FROM f
-- columns: i: int | None (INT)

SELECT MIN(ARRAY[]), MAX(ARRAY[i]) FROM f
-- columns: min: None (None)
-- columns: max: list[int] | None (ARRAY<INT>)

SELECT ARRAY[(1, 2)], (ROW(1, 2)).f1, ('(1,2)'::nope).x
-- columns: array: list[tuple[typing.Any, ...]] (ARRAY<RECORD>)
-- columns: f1: None (None)
-- columns: x: None (None)

SELECT CAST(NULL AS INT ARRAY)[1], CAST(NULL AS p[])
-- columns: int array: int | None (INT)
-- columns: p: list | None (ARRAY<P>)

SELECT j.* FROM (f JOIN p ON true) AS j
-- columns: i: int | None (INT)
-- columns: tx: str | None (TEXT)
-- columns: iv: datetime.timedelta | None (INTERVAL)
-- columns: dt: datetime.date | None (DATE)
-- columns: vb: str | None (VARBIT)
-- columns: c: typing.Literal[1, 2] | None (INT)
-- columns: id: int (INT)
-- columns: name: str (TEXT)

SELECT * FROM (f JOIN p ON true) AS j
-- columns: i: int | None (INT)
-- columns: tx: str | None (TEXT)
-- columns: iv: datetime.timedelta | None (INTERVAL)
-- columns: dt: datetime.date | None (DATE)
-- columns: vb: str | None (VARBIT)
-- columns: c: typing.Literal[1, 2] | None (INT)
-- columns: id: int (INT)
-- columns: name: str (TEXT)

SELECT g.* FROM f, LATERAL generate_series(1, 2) AS g
-- columns: g: int (INT)

SELECT * FROM f, LATERAL generate_series(1, 2) AS g
-- columns: i: int | None (INT)
-- columns: tx: str | None (TEXT)
-- columns: iv: datetime.timedelta | None (INTERVAL)
-- columns: dt: datetime.date | None (DATE)
-- columns: vb: str | None (VARBIT)
-- columns: c: typing.Literal[1, 2] | None (INT)
-- columns: g: int (INT)

SELECT *
-- columns: *: None (None)

SELECT nope.*
-- columns: *: None (None)

SELECT * FROM p FULL JOIN p AS q USING (id) WHERE p.id IS NOT NULL AND q.id IS NOT NULL
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: name: str (TEXT)

SELECT * FROM p JOIN p AS q USING (p.id)
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: name: str (TEXT)

SELECT * FROM p NATURAL JOIN c, f
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: pid: int | None (INT)
-- columns: arr: list[int] | None (ARRAY<INT>)
-- columns: i: int | None (INT)
-- columns: tx: str | None (TEXT)
-- columns: iv: datetime.timedelta | None (INTERVAL)
-- columns: dt: datetime.date | None (DATE)
-- columns: vb: str | None (VARBIT)
-- columns: c: typing.Literal[1, 2] | None (INT)

SELECT * FROM p JOIN p AS q USING (id) CROSS JOIN g
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: name: str (TEXT)
-- columns: a: int | None (INT)
-- columns: b: int | None (INT)

SELECT * FROM p JOIN c USING (nope)
-- columns: *: None (None)

SELECT i FROM f WHERE (i IS NULL AND i IS NOT NULL) OR (tx IS NULL AND tx IS NOT NULL)
-- columns: i: int | None (INT)

SELECT i FROM f WHERE NULL IS DISTINCT FROM i
-- columns: i: int (INT)

SELECT CASE WHEN (c = 1) THEN 0 ELSE c END AS x, CASE WHEN 1 = c THEN 0 ELSE c END AS y FROM f
-- columns: x: typing.Literal[0, 2] | None (INT)
-- columns: y: typing.Literal[0, 2] | None (INT)

SELECT i FROM f WHERE EXISTS (SELECT 1 FROM g WHERE g.a = f.i UNION SELECT 1)
-- columns: i: int | None (INT)

SELECT c FROM f WHERE EXISTS (SELECT 1 FROM g WHERE f.c = 1 AND g.a = f.i)
-- columns: c: typing.Literal[1] (INT)

SELECT m FROM mt
-- columns: m: None (MOOD)

SELECT (p).a, (p).b FROM pt
-- columns: a: int | None (INT)
-- columns: b: str | None (TEXT)

SELECT c FROM gt
-- columns: c: int | None (INT)

SELECT * FROM fv()
-- columns: id: int (INT)

SELECT unnest(ARRAY[ARRAY[1, 2]]) AS x
-- columns: x: int | None (INT)

SELECT CASE WHEN i > 0 THEN 1 ELSE dt END AS x FROM f
-- columns: x: None (None)

SELECT percentile_disc(ARRAY[0.5]) WITHIN GROUP (ORDER BY nope) AS x FROM f
-- columns: x: None (None)

SELECT value FROM jsonb_array_elements('[1]')
-- columns: value: typing.Any (JSONB)

SELECT key, value FROM json_each('{}')
-- columns: key: str (TEXT)
-- columns: value: typing.Any (JSON)

SELECT * FROM jsonb_populate_record(NULL, '{}')
-- columns: *: None (None)

SELECT i FROM f GROUP BY 5
-- columns: i: int | None (INT)

SELECT * FROM (SELECT 1 AS a) s GROUP BY a
-- columns: a: int (None)

WITH w AS (SELECT 1 AS a) SELECT * FROM w GROUP BY a
-- columns: a: int (None)

SELECT w.* FROM (SELECT 1 AS a) w GROUP BY w.a
-- columns: a: int (None)

SELECT p.*, c.* FROM p JOIN c ON c.pid = p.id GROUP BY p.id
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: id: int (INT)
-- columns: pid: int (INT)
-- columns: arr: list[int] | None (ARRAY<INT>)

SELECT s FROM (SELECT 1 AS a) s
-- columns: s: None (None)

SELECT * FROM ut
-- columns: a: int | None (INT)
-- columns: b: None (MYSTERY)

SELECT * FROM f, LATERAL generate_series(1, i)
-- columns: i: int | None (INT)
-- columns: tx: str | None (TEXT)
-- columns: iv: datetime.timedelta | None (INTERVAL)
-- columns: dt: datetime.date | None (DATE)
-- columns: vb: str | None (VARBIT)
-- columns: c: typing.Literal[1, 2] | None (INT)
-- columns: generate_series: int (INT)

SELECT x.* FROM f
-- columns: *: None (None)

WITH w AS (SELECT DISTINCT i FROM f) SELECT * FROM (WITH w AS (SELECT i FROM f) SELECT * FROM w) x
-- columns: i: int | None (INT)

SELECT 1 AS x FROM c WHERE c.pid IN (SELECT 1 UNION SELECT 2)
-- columns: x: int (None)

SELECT 1 AS x FROM c WHERE c.pid IN (SELECT * FROM p)
-- columns: x: int (None)

SELECT i / (2) AS a, i / NULL AS b FROM f
-- columns: a: int | None (INT)
-- columns: b: int | None (INT)

SELECT 0xffffffffffffffffffffffffffffffffffffffff AS a
-- columns: a: decimal.Decimal (None)

SELECT * FROM v2
-- columns: id: int (INT)

(SELECT * FROM bad)
-- columns: *: None (None)

SELECT (pt.p).* FROM pt
-- columns: a: int | None (INT)
-- columns: b: str | None (TEXT)

SELECT CAST(NULL AS p[])
-- columns: p: list | None (ARRAY<P>)

SELECT CAST(NULL AS pair[])
-- columns: pair: list[tuple[int | None, str | None]] | None (ARRAY<DUO>)

SELECT (c.arr)[1].x FROM c
-- columns: x: None (None)

SELECT (pt.p).a.b FROM pt
-- columns: b: None (None)

SELECT NULLIF(nope, 1) FROM f
-- columns: nullif: None (None)

SELECT NULLIF(NULL, 1)
-- columns: nullif: None (None)

SELECT bad FROM bad GROUP BY 1
-- columns: bad: None (None)

SELECT (SELECT x.id FROM p x, c x)
-- columns: id: int | None (INT)

SELECT NVL(tx, tx) FROM f
-- columns: nvl: None (None)

SELECT 0x1F
-- columns: ?column?: int (None)

SELECT x.c FROM f x WHERE x.c = 1
-- columns: c: typing.Literal[1] (INT)

SELECT (c) FROM f WHERE c = 1
-- columns: c: typing.Literal[1] (INT)

SELECT f.c FROM f WHERE c = 1
-- columns: c: typing.Literal[1] (INT)

SELECT nope.* FROM p
-- columns: *: None (None)

SELECT CAST(NULL AS BINARY LARGE OBJECT)
-- columns: blob: bytes | None (VARBINARY)

SELECT * FROM json_array_elements('[1]')
-- columns: value: typing.Any (JSON)

SELECT MOD(i, 2) FROM f
-- columns: mod: int | None (INT)

SELECT * FROM p, (SELECT 1) GROUP BY p.id
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: ?column?: int (None)

SELECT 1 FROM ptt WHERE (ptt.q)."*" IS NULL
-- columns: ?column?: int (None)

SELECT nope FROM p GROUP BY id
-- columns: nope: None (None)

SELECT * FROM p, pg_catalog.pg_nothing GROUP BY p.id
-- columns: *: None (None)

SELECT * FROM p, (c JOIN f ON true) AS j GROUP BY p.id
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: id: int (INT)
-- columns: pid: int | None (INT)
-- columns: arr: list[int] | None (ARRAY<INT>)
-- columns: i: int | None (INT)
-- columns: tx: str | None (TEXT)
-- columns: iv: datetime.timedelta | None (INTERVAL)
-- columns: dt: datetime.date | None (DATE)
-- columns: vb: str | None (VARBIT)
-- columns: c: typing.Literal[1, 2] | None (INT)

SELECT * FROM p, unnest(ARRAY[1]) GROUP BY p.id
-- columns: id: int (INT)
-- columns: name: str (TEXT)
-- columns: unnest: int | None (INT)

SELECT * FROM p, pg_nothing() GROUP BY p.id
-- columns: *: None (None)

SELECT * FROM v3
-- columns: *: None (None)

SELECT (pt.p).f(1) FROM pt
-- columns: p: None (None)

SELECT 1 FROM pk2 WHERE pk2.x = pk2.y
-- columns: ?column?: int (None)

SELECT x FROM pg_catalog.pg_nothing x
-- columns: x: None (None)

SELECT coalesce((ptt.q)."*", 1) AS n FROM ptt
-- columns: n: int (None)
```

Name rules:

```python
# error: [rejected-query] "no PostgreSQL `range_merge` takes (INT)"
q1 = '--sql\nSELECT RANGE_MERGE(i) AS x FROM f'
# error: [rejected-query] "no PostgreSQL `stddev` takes (INTERVAL)"
q2 = '--sql\nSELECT STDDEV(iv) AS x FROM f'
# error: [rejected-query] "no PostgreSQL `sqrt` takes (TEXT)"
q3 = '--sql\nSELECT SQRT(tx) AS x FROM f'
# error: [unsupported-syntax] "expression `TIMEZONE('UTC', dt)` is not typed"
q4 = "--sql\nSELECT TIMEZONE('UTC', dt) AS x FROM f"
# error: [rejected-query] "no PostgreSQL `date_trunc` takes (unknown, TEXT)"
q5 = "--sql\nSELECT DATE_TRUNC('day', tx) AS x FROM f"
q6 = '--sql\nSELECT LTRIM(vb) AS x FROM f'
# error: [unsupported-syntax] "expression `RANDOM(1.5::FLOAT8, 2.5::FLOAT8)` is not typed"
q7 = '--sql\nSELECT RANDOM(1.5::float8, 2.5::float8) AS x FROM f'
# error: [rejected-query] "PostgreSQL cannot match argument types INT and TEXT"
q8 = '--sql\nSELECT COALESCE(i, tx) AS x FROM f'
# error: [rejected-query] "PostgreSQL cannot match argument types INT and TEXT"
q9 = '--sql\nSELECT COALESCE(c, tx) AS x FROM f'
q10 = '--sql\nSELECT COALESCE(c, vb) AS x, CASE WHEN i > 0 THEN c ELSE vb END AS y FROM f'
q11 = '--sql\nSELECT (SELECT 1) AS x FROM c LEFT JOIN p ON p.id = c.pid'
# error: [foreign-key-mismatch] "c.pid references p.id, not c.id"
q12 = '--sql\nSELECT p.name AS x FROM c LEFT JOIN p ON c.pid = c.id'
q13 = '--sql\nSELECT (SELECT DISTINCT p.name FROM p WHERE p.id = c.pid) AS x FROM c'
q14 = '--sql\nWITH w AS (SELECT * FROM p) SELECT (SELECT w.name FROM w WHERE w.id = c.pid) AS x FROM c'
q15 = '--sql\nSELECT (SELECT p.name FROM p WHERE p.id = p.id) AS x FROM c'
q16 = '--sql\nSELECT (SELECT p.name FROM p WHERE ((p.id) = c.pid)) AS x FROM c'
q17 = '--sql\nSELECT (SELECT p.name FROM p WHERE public.p.id = c.pid) AS x FROM c'
q18 = '--sql\nSELECT o.n AS x FROM c OUTER APPLY (SELECT count(*) AS n FROM p) o'
q19 = '--sql\nSELECT o.n AS x FROM c LEFT JOIN (SELECT count(*) AS n FROM p) o ON (TRUE)'
# error: [rejected-query] "`'a'` is not valid input for PostgreSQL `integer`"
q20 = "--sql\nSELECT c.id / (1) AS x, c.id / 'a' AS y FROM c"
q21 = '--sql\nSELECT c.id + 1 AS x FROM c GROUP BY ROLLUP (c.id + 1)'
q22 = '--sql\nSELECT c.id AS x FROM c WHERE c.id = ANY ((ARRAY[1, 2]))'
q23 = '--sql\nSELECT c.id = ANY (c.arr) AS x, c.id = ANY ((ARRAY[1, 2])) AS y FROM c'
# error: [unknown-table] "table `nope` is not defined in the schema"
q24 = '--sql\nSELECT c.id = ANY ((SELECT * FROM nope)) AS x FROM c'
q25 = '--sql\nSELECT sum(c.id) OVER w AS x FROM c WINDOW w AS (ORDER BY c.id)'
# error: [unknown-function] "function `nvl` is not known to sqlty, so its result is untyped"
q26 = '--sql\nSELECT NVL(a, b) AS x FROM g'
q27 = '--sql\nSELECT |/ 4.0, @ -1, ~ 1, - i, + i FROM f'
q28 = '--sql\nSELECT - iv, @ i FROM f'
# error: [unsupported-syntax] "expression `i!` is not typed"
q29 = '--sql\nSELECT i ! FROM f'
q30 = '--sql\nSELECT s FROM (SELECT 1) s'
q31 = '--sql\nSELECT i FROM f WHERE c = 1'
q32 = '--sql\nSELECT y FROM vs WHERE x = 1'
q33 = '--sql\nSELECT excluded.i FROM f'
# error: [unsupported-syntax] "`*` reads view `bad`, whose columns are not typed"
q34 = '--sql\nSELECT * FROM bad'
# error: [unsupported-syntax] "`*` reads view `bad`, whose columns are not typed"
q35 = '--sql\nSELECT bad.* FROM bad'
# error: [unknown-table] "table `nope` is not defined in the schema"
# error: [unsupported-syntax] "`*` reads view `bad`, whose columns are not typed"
q36 = '--sql\nSELECT * FROM bad, (SELECT * FROM nope) n'
# error: [unknown-function] "table function `f` is not known to sqlty"
# error: [unsupported-syntax] "`*` reads table function, which sqlty does not read the columns of"
q37 = '--sql\nSELECT * FROM bad CROSS JOIN LATERAL f()'
# error: [unknown-type] "type `a.b` has no Python type"
q38 = '--sql\nSELECT CAST(i AS a.b) FROM f'
# error: [unknown-column] "type `p` has no field `nope`"
q39 = '--sql\nSELECT (p).name, (p).*, (p).nope FROM p'
q40 = '--sql\nSELECT CASE WHEN true THEN c ELSE i END FROM f'
# error: [unsupported-syntax] "expression `MIN(ARRAY[])` is not typed"
q41 = '--sql\nSELECT MIN(ARRAY[]), MAX(ARRAY[i]) FROM f'
# error: [unknown-type] "type `nope` has no Python type"
# error: [unsupported-syntax] "expression `(ROW(1, 2)).f1` is not typed"
q42 = "--sql\nSELECT ARRAY[(1, 2)], (ROW(1, 2)).f1, ('(1,2)'::nope).x"
q43 = '--sql\nSELECT CAST(NULL AS INT ARRAY)[1], CAST(NULL AS p[])'
q44 = '--sql\nSELECT j.* FROM (f JOIN p ON true) AS j'
q45 = '--sql\nSELECT * FROM (f JOIN p ON true) AS j'
q46 = '--sql\nSELECT g.* FROM f, LATERAL generate_series(1, 2) AS g'
q47 = '--sql\nSELECT * FROM f, LATERAL generate_series(1, 2) AS g'
# error: [rejected-query] "PostgreSQL rejects `SELECT *` with no FROM: it selects no columns"
q48 = '--sql\nSELECT *'
# error: [unknown-table] "`nope` in `nope.*` is not a table or alias in the FROM clause"
q49 = '--sql\nSELECT nope.*'
q50 = '--sql\nSELECT * FROM p FULL JOIN p AS q USING (id) WHERE p.id IS NOT NULL AND q.id IS NOT NULL'
q51 = '--sql\nSELECT * FROM p JOIN p AS q USING (p.id)'
q52 = '--sql\nSELECT * FROM p NATURAL JOIN c, f'
q53 = '--sql\nSELECT * FROM p JOIN p AS q USING (id) CROSS JOIN g'
# error: [unsupported-syntax] "`*` could not be expanded into columns"
q54 = '--sql\nSELECT * FROM p JOIN c USING (nope)'
q55 = '--sql\nSELECT i FROM f WHERE (i IS NULL AND i IS NOT NULL) OR (tx IS NULL AND tx IS NOT NULL)'
q56 = '--sql\nSELECT i FROM f WHERE NULL IS DISTINCT FROM i'
q57 = '--sql\nSELECT CASE WHEN (c = 1) THEN 0 ELSE c END AS x, CASE WHEN 1 = c THEN 0 ELSE c END AS y FROM f'
q58 = '--sql\nSELECT i FROM f WHERE EXISTS (SELECT 1 FROM g WHERE g.a = f.i UNION SELECT 1)'
q59 = '--sql\nSELECT c FROM f WHERE EXISTS (SELECT 1 FROM g WHERE f.c = 1 AND g.a = f.i)'
# error: [unknown-type] "column `mt.m` has type `MOOD`, which has no Python type"
q60 = '--sql\nSELECT m FROM mt'
q61 = '--sql\nSELECT (p).a, (p).b FROM pt'
q62 = '--sql\nSELECT c FROM gt'
q63 = '--sql\nSELECT * FROM fv()'
q64 = '--sql\nSELECT unnest(ARRAY[ARRAY[1, 2]]) AS x'
# error: [rejected-query] "PostgreSQL cannot match CASE types INT and DATE"
q65 = '--sql\nSELECT CASE WHEN i > 0 THEN 1 ELSE dt END AS x FROM f'
# error: [unknown-column] "column `nope` does not exist in `f`"
q66 = '--sql\nSELECT percentile_disc(ARRAY[0.5]) WITHIN GROUP (ORDER BY nope) AS x FROM f'
q67 = "--sql\nSELECT value FROM jsonb_array_elements('[1]')"
q68 = "--sql\nSELECT key, value FROM json_each('{}')"
# error: [unsupported-syntax] "`*` reads table function jsonb_populate_record, which sqlty does not read the columns of"
q69 = "--sql\nSELECT * FROM jsonb_populate_record(NULL, '{}')"
# error: [position-out-of-range] "GROUP BY position 5 is not in the select list (1 column)"
q70 = '--sql\nSELECT i FROM f GROUP BY 5'
q71 = '--sql\nSELECT * FROM (SELECT 1 AS a) s GROUP BY a'
q72 = '--sql\nWITH w AS (SELECT 1 AS a) SELECT * FROM w GROUP BY a'
q73 = '--sql\nSELECT w.* FROM (SELECT 1 AS a) w GROUP BY w.a'
# error: [ungrouped-column] "column `c.arr` must appear in GROUP BY or be used in an aggregate function"
# error: [ungrouped-column] "column `c.id` must appear in GROUP BY or be used in an aggregate function"
# error: [ungrouped-column] "column `c.pid` must appear in GROUP BY or be used in an aggregate function"
q74 = '--sql\nSELECT p.*, c.* FROM p JOIN c ON c.pid = p.id GROUP BY p.id'
q75 = '--sql\nSELECT s FROM (SELECT 1 AS a) s'
# error: [unknown-type] "column `ut.b` has type `MYSTERY`, which has no Python type"
q76 = '--sql\nSELECT * FROM ut'
q77 = '--sql\nSELECT * FROM f, LATERAL generate_series(1, i)'
# error: [unknown-table] "`x` in `x.*` is not a table or alias in the FROM clause"
q78 = '--sql\nSELECT x.* FROM f'
# error: [unused-cte] "CTE `w` is never read"
q79 = '--sql\nWITH w AS (SELECT DISTINCT i FROM f) SELECT * FROM (WITH w AS (SELECT i FROM f) SELECT * FROM w) x'
q80 = '--sql\nSELECT 1 AS x FROM c WHERE c.pid IN (SELECT 1 UNION SELECT 2)'
# error: [rejected-query] "PostgreSQL rejects a subquery of 2 columns where 1 is expected"
q81 = '--sql\nSELECT 1 AS x FROM c WHERE c.pid IN (SELECT * FROM p)'
q82 = '--sql\nSELECT i / (2) AS a, i / NULL AS b FROM f'
q83 = '--sql\nSELECT 0xffffffffffffffffffffffffffffffffffffffff AS a'
q84 = '--sql\nSELECT * FROM v2'
# error: [unsupported-syntax] "`*` reads view `bad`, whose columns are not typed"
q85 = '--sql\n(SELECT * FROM bad)'
q86 = '--sql\nSELECT (pt.p).* FROM pt'
q87 = '--sql\nSELECT CAST(NULL AS p[])'
q88 = '--sql\nSELECT CAST(NULL AS pair[])'
# error: [unsupported-syntax] "expression `(c.arr)[1].x` is not typed"
q89 = '--sql\nSELECT (c.arr)[1].x FROM c'
# error: [unsupported-syntax] "expression `(pt.p).a.b` is not typed"
q90 = '--sql\nSELECT (pt.p).a.b FROM pt'
# error: [unknown-column] "column `nope` does not exist in `f`"
q91 = '--sql\nSELECT NULLIF(nope, 1) FROM f'
# error: [unsupported-syntax] "expression `NULLIF(NULL, 1)` is not typed"
q92 = '--sql\nSELECT NULLIF(NULL, 1)'
q93 = '--sql\nSELECT bad FROM bad GROUP BY 1'
# error: [duplicate-alias] "table name `x` is specified more than once | related[42:43]: `x` is first used here"
q94 = '--sql\nSELECT (SELECT x.id FROM p x, c x)'
# error: [unknown-function] "function `nvl` is not known to sqlty, so its result is untyped"
q95 = '--sql\nSELECT NVL(tx, tx) FROM f'
q96 = '--sql\nSELECT 0x1F'
q97 = '--sql\nSELECT x.c FROM f x WHERE x.c = 1'
q98 = '--sql\nSELECT (c) FROM f WHERE c = 1'
q99 = '--sql\nSELECT f.c FROM f WHERE c = 1'
# error: [unknown-table] "`nope` in `nope.*` is not a table or alias in the FROM clause"
q100 = '--sql\nSELECT nope.* FROM p'
q101 = '--sql\nSELECT CAST(NULL AS BINARY LARGE OBJECT)'
q102 = "--sql\nSELECT * FROM json_array_elements('[1]')"
q103 = '--sql\nSELECT MOD(i, 2) FROM f'
# error: [ungrouped-column] "column `unnamed_subquery.?column?` must appear in GROUP BY or be used in an aggregate function"
q104 = '--sql\nSELECT * FROM p, (SELECT 1) GROUP BY p.id'
q105 = '--sql\nSELECT 1 FROM ptt WHERE (ptt.q)."*" IS NULL'
# error: [unknown-column] "column `nope` does not exist in `p`"
q106 = '--sql\nSELECT nope FROM p GROUP BY id'
# error: [unsupported-syntax] "`*` reads system catalog pg_nothing, which sqlty does not read the columns of"
q107 = '--sql\nSELECT * FROM p, pg_catalog.pg_nothing GROUP BY p.id'
# error: [ungrouped-column] "column `j.arr` must appear in GROUP BY or be used in an aggregate function"
# error: [ungrouped-column] "column `j.c` must appear in GROUP BY or be used in an aggregate function"
# error: [ungrouped-column] "column `j.dt` must appear in GROUP BY or be used in an aggregate function"
# error: [ungrouped-column] "column `j.i` must appear in GROUP BY or be used in an aggregate function"
# error: [ungrouped-column] "column `j.id` must appear in GROUP BY or be used in an aggregate function"
# error: [ungrouped-column] "column `j.iv` must appear in GROUP BY or be used in an aggregate function"
# error: [ungrouped-column] "column `j.pid` must appear in GROUP BY or be used in an aggregate function"
# error: [ungrouped-column] "column `j.tx` must appear in GROUP BY or be used in an aggregate function"
# error: [ungrouped-column] "column `j.vb` must appear in GROUP BY or be used in an aggregate function"
q108 = '--sql\nSELECT * FROM p, (c JOIN f ON true) AS j GROUP BY p.id'
# error: [ungrouped-column] "column `unnest.unnest` must appear in GROUP BY or be used in an aggregate function"
q109 = '--sql\nSELECT * FROM p, unnest(ARRAY[1]) GROUP BY p.id'
# error: [unknown-function] "table function `pg_nothing` is not known to sqlty"
# error: [unsupported-syntax] "`*` reads table function pg_nothing, which sqlty does not read the columns of"
q110 = '--sql\nSELECT * FROM p, pg_nothing() GROUP BY p.id'
# error: [unsupported-syntax] "`*` reads view `v3`, whose columns are not typed"
q111 = '--sql\nSELECT * FROM v3'
# error: [unsupported-syntax] "expression `(pt.p).f(1)` is not typed"
q112 = '--sql\nSELECT (pt.p).f(1) FROM pt'
# error: [entity-mismatch] "pk2.x holds pk2.x keys, pk2.y holds pk2.y keys"
q113 = '--sql\nSELECT 1 FROM pk2 WHERE pk2.x = pk2.y'
q114 = '--sql\nSELECT x FROM pg_catalog.pg_nothing x'
q115 = '--sql\nSELECT coalesce((ptt.q)."*", 1) AS n FROM ptt'
```

## Statements (postgres)

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT, c INT NOT NULL DEFAULT 1, UNIQUE (a));
CREATE TABLE u (a INT, b TEXT);
CREATE FUNCTION f() RETURNS TRIGGER AS $$ BEGIN RETURN NEW;
END $$ LANGUAGE plpgsql;
CREATE TABLE trg (a INT);
CREATE TRIGGER x BEFORE UPDATE ON trg FOR EACH ROW EXECUTE FUNCTION f();
```

Columns:

```sql
UPDATE t SET (a, b) = (1, 'x') RETURNING a, b
-- columns: a: int (INT)
-- columns: b: str | None (TEXT)

UPDATE t SET (a, nope) = (1, 'x')
-- columns: None

INSERT INTO t (a) VALUES (1) ON CONFLICT (a) DO UPDATE SET (b, c) = ('x', 2) RETURNING a, b
-- columns: a: int (INT)
-- columns: b: str | None (TEXT)

INSERT INTO t (a) VALUES (1) ON CONFLICT DO NOTHING
-- columns: None

MERGE INTO t USING u ON t.a = u.a WHEN MATCHED THEN UPDATE SET (a, b) = (1, 'x')
-- columns: None

INSERT INTO t SELECT * FROM nope
-- columns: None

INSERT INTO nope VALUES (1)
-- columns: None

UPDATE ONLY t SET a = 1 RETURNING a
-- columns: a: int (INT)

UPDATE trg SET a = 1 RETURNING a
-- columns: a: int | None (INT)

UPDATE t* SET a = 1 RETURNING a
-- columns: a: int (INT)

DELETE FROM t USING u WHERE t.a = u.a RETURNING t.a
-- columns: a: int (INT)
```

Name rules:

```python
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `t`: add a `WHERE`, or `WHERE true` to mean it"
q1 = "--sql\nUPDATE t SET (a, b) = (1, 'x') RETURNING a, b"
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `t`: add a `WHERE`, or `WHERE true` to mean it"
# error: [unknown-column] "column `nope` does not exist in `t`"
q2 = "--sql\nUPDATE t SET (a, nope) = (1, 'x')"
q3 = "--sql\nINSERT INTO t (a) VALUES (1) ON CONFLICT (a) DO UPDATE SET (b, c) = ('x', 2) RETURNING a, b"
q4 = '--sql\nINSERT INTO t (a) VALUES (1) ON CONFLICT DO NOTHING'
q5 = "--sql\nMERGE INTO t USING u ON t.a = u.a WHEN MATCHED THEN UPDATE SET (a, b) = (1, 'x')"
# error: [unknown-table] "table `nope` is not defined in the schema"
q6 = '--sql\nINSERT INTO t SELECT * FROM nope'
# error: [unknown-table] "table `nope` is not defined in the schema"
q7 = '--sql\nINSERT INTO nope VALUES (1)'
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `t`: add a `WHERE`, or `WHERE true` to mean it"
q8 = '--sql\nUPDATE ONLY t SET a = 1 RETURNING a'
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `trg`: add a `WHERE`, or `WHERE true` to mean it"
q9 = '--sql\nUPDATE trg SET a = 1 RETURNING a'
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `t`: add a `WHERE`, or `WHERE true` to mean it"
q10 = '--sql\nUPDATE t* SET a = 1 RETURNING a'
q11 = '--sql\nDELETE FROM t USING u WHERE t.a = u.a RETURNING t.a'
```

## Statements (mysql)

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT, c INT NOT NULL DEFAULT 1);
CREATE TABLE u (a INT, b TEXT);
```

Columns:

```sql
UPDATE t JOIN u ON t.a = u.a SET (t.a, u.b) = (1, 'x')
-- columns: None

INSERT INTO t VALUES (1, 'x', 2) ON DUPLICATE KEY UPDATE a = 1 RETURNING a
-- columns: a: int (INT)

INSERT INTO t SET (a, b) = (1, 'x')
-- columns: None

UPDATE (SELECT 1 AS a) AS x SET a = 1
-- columns: None
```

Name rules:

```python
# error: [unparsed-query] "query does not parse: unsupported in this dialect"
q1 = "--sql\nUPDATE t JOIN u ON t.a = u.a SET (t.a, u.b) = (1, 'x')"
# error: [rejected-query] "MySQL has no `RETURNING`; MariaDB has it with dialect = "mariadb""
q2 = "--sql\nINSERT INTO t VALUES (1, 'x', 2) ON DUPLICATE KEY UPDATE a = 1 RETURNING a"
# error: [unparsed-query] "query does not parse: unsupported in this dialect"
q3 = "--sql\nINSERT INTO t SET (a, b) = (1, 'x')"
q4 = '--sql\nUPDATE (SELECT 1 AS a) AS x SET a = 1'
```

## Statements (sqlite)

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT, c INT NOT NULL DEFAULT 1);
CREATE TABLE u (a INT, b TEXT);
```

Columns:

```sql
INSERT INTO t VALUES (1, 'x', 2) ON CONFLICT DO UPDATE SET (a, b) = (2, 'y') RETURNING a
-- columns: a: int (INT)
```

Name rules:

```python
# error:
q1 = "--sql\nINSERT INTO t VALUES (1, 'x', 2) ON CONFLICT DO UPDATE SET (a, b) = (2, 'y') RETURNING a"
```

## Statements (clickhouse)

```toml
[tool.sqlty]
dialect = "clickhouse"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT);
```

Columns:

```sql
INSERT INTO TABLE FUNCTION remote('x', t) (a) SELECT a FROM t
-- columns: None

INSERT INTO TABLE FUNCTION remote('x', t) (a) SELECT a FROM t RETURNING a
-- columns: a: None (None)
```

Name rules:

```python
# error:
q1 = "--sql\nINSERT INTO TABLE FUNCTION remote('x', t) (a) SELECT a FROM t"
q2 = "--sql\nINSERT INTO TABLE FUNCTION remote('x', t) (a) SELECT a FROM t RETURNING a"
```

## JSON shapes (postgres)

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, j JSONB);
CREATE TYPE n AS (child n);
CREATE TABLE r (x n);
```

```sql
SELECT jsonb_build_object('a', 1) -> ('a') AS x, jsonb_build_object('a', 1) -> 'a'::text AS y
-- json: x: integer
-- json: y: integer

SELECT COALESCE((NULL), jsonb_build_object('a', 1)) AS x
-- json: x: {a: integer}

SELECT jsonb_agg(a) -> (0) AS x, jsonb_agg(a) -> -1 AS y, jsonb_agg(a) -> max(a) AS z FROM t
-- json: x: integer
-- json: y: integer

SELECT jsonb_build_object('a', 1) #> ('{a}') AS x, jsonb_build_object('a', 1) #> ARRAY['a'] AS y, jsonb_build_object('a', 1) #> '{}' AS z
-- json: x: integer
-- json: y: integer
-- json: z: {a: integer}

SELECT jsonb_build_object(a::text, 1) -> 'k' AS x, jsonb_agg(a) -> 'k' AS y, jsonb_agg(a) #> '{0}' AS z FROM t GROUP BY a
-- json: x: integer
-- json: z: integer

SELECT jsonb_agg(u) FILTER (WHERE (u IS NOT NULL AND u.a > 0) AND nope.* IS NOT NULL) AS x FROM t LEFT JOIN t u ON u.a = t.a
-- json: x: [{a: integer, j: any | null}]

SELECT jsonb_build_object('x', j -> 0) AS x, jsonb_build_object('a', 1) #> '{a,b}' AS y FROM t
-- json: x: {x: any | null}

SELECT NULLIF(jsonb_build_object('a', 1), '{}') -> 'a' AS x, jsonb_build_object('a') AS y
-- json: x: integer

WITH w AS (DELETE FROM t) SELECT to_jsonb(w) AS x FROM w
-- json: None

WITH w AS (SELECT jsonb_build_object('a', 1) AS d) SELECT to_jsonb(w) AS x FROM w
-- json: x: {d: {a: integer}}

SELECT to_jsonb(r) AS x FROM r
-- json: x: {x: {child: {child: {child: {child: {child: {child: {child: {child: {child: any | null} | null} | null} | null} | null} | null} | null} | null} | null} | null}
```

## JSON shapes (mysql)

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, j JSONB);
CREATE TYPE n AS (child n);
CREATE TABLE r (x n);
```

```sql
SELECT JSON_OBJECT('a', a > 0) AS x FROM t
-- json: x: {a: any}
```

## Parameters (postgres)

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE f (i INT, tx TEXT, arr INT[], d DATE);
CREATE TABLE g (a INT NOT NULL);
```

```sql
SELECT 1 FROM f WHERE $1 LIKE ANY(ARRAY['a'])
-- params: 1: str (TEXT)

SELECT 1 FROM f WHERE tx ~ ANY($1)
-- params: 1: list[str] (ARRAY<TEXT>)

SELECT 1 FROM f WHERE ANY($1) = i
-- params: 1: list[int] (ARRAY<INT>)

SELECT 1 FROM f WHERE arr @> $1
-- params: 1: list[int] (ARRAY<INT>)

SELECT 1 FROM f WHERE $1 && arr
-- params: 1: list[int] (ARRAY<INT>)

SELECT $1 || arr FROM f
-- params: 1: list[int] (ARRAY<INT>)

SELECT * FROM (SELECT 1 FROM nope) s WHERE $1 = 1
-- params: 1: int (None)

INSERT INTO g VALUES ($1), ($2, $3)
-- params: 1: int (INT) NOT NULL
-- params: 2: int (INT) NOT NULL
-- params: 3: None (None)

SELECT 1 FROM f WHERE i = ALL(ARRAY[$1])
-- params: 1: int (INT)

SELECT 1 FROM f WHERE tx LIKE ALL($1)
-- params: 1: list[str] (ARRAY<TEXT>)

SELECT 1 FROM nope WHERE a = $1
-- params: 1: None (None)

VALUES ($1)
-- params: 1: None (None)

SELECT 1 FROM f WHERE ANY(arr) = $1
-- params: 1: None (None)

SELECT 1 FROM f WHERE $1 = ANY(i)
-- params: 1: None (None)

SELECT 1 FROM f WHERE $1 IN (SELECT NULL)
-- params: 1: None (None)

SELECT 1 FROM f x, g x WHERE x.i = $1
-- params: 1: int (INT)

SELECT * FROM (TABLE g) s WHERE s.a = $1
-- params: 1: int (INT)

SELECT 1 FROM f WHERE $1 = ANY(nope)
-- params: 1: None (None)

SELECT 1 FROM f WHERE $1 IN (SELECT x.i FROM f x, g x)
-- params: 1: int (INT)

TABLE g LIMIT $1
-- params: 1: int (BIGINT)

SELECT 1 FROM f WHERE $1 IN (SELECT * FROM nope)
-- params: 1: None (None)

SELECT 1 FROM f WHERE $1 IN (SELECT i, tx FROM f)
-- params: 1: None (None)

SELECT 1 FROM f WHERE ANY(f.arr) = $1
-- params: 1: None (None)

SELECT 1 FROM f WHERE ANY(f.arr, 1) = $1
-- params: 1: None (None)

UPDATE g SET nope = $1
-- params: 1: None (None)
```

## Parameters (duckdb)

```toml
[tool.sqlty]
dialect = "duckdb"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE f (i INT, tx TEXT, arr INT[], d DATE);
CREATE TABLE g (a INT NOT NULL);
```

```sql
SELECT a FROM g WHERE a = ? UNION TABLE g
-- params: 1: int (INT)
```

## Parameters (mysql)

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE f (i INT, tx TEXT, arr INT[], d DATE);
CREATE TABLE g (a INT NOT NULL);
```

```sql
SELECT 1 FROM f WHERE i = ANY(?)
-- params: 1: None (None)

SELECT 1 FROM f WHERE ANY(?) = i
-- params: 1: None (None)

SELECT 1 FROM f WHERE i = ANY(SELECT ?)
-- params: 1: None (None)
```

## Parameters (clickhouse)

```toml
[tool.sqlty]
dialect = "clickhouse"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE f (i INT, tx TEXT, arr INT[], d DATE);
CREATE TABLE g (a INT NOT NULL);
```

```sql
INSERT INTO TABLE FUNCTION remote('x', f) (i) VALUES (1)
-- params:
```

## Parameters (snowflake)

```toml
[tool.sqlty]
dialect = "snowflake"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE f (i INT, tx TEXT, arr INT[], d DATE);
CREATE TABLE g (a INT NOT NULL);
```

```sql
SELECT 1 FROM f WHERE tx LIKE ANY (?, ?)
-- params: 1: str (TEXT)
-- params: 2: str (TEXT)

SELECT 1 FROM f WHERE tx LIKE ANY (?)
-- params: 1: str (TEXT)
```

## Rules of columns (postgres)

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT);
CREATE VIEW v AS SELECT * FROM nope;
```

```sql
SELECT (t).*, t.* FROM t
-- rules: a: - / -
-- rules: b: - / -
-- rules: a: - / -
-- rules: b: - / -

VALUES (1)
-- rules: column1: - / -

SELECT -nope
-- rules: ?column?: - / -

SELECT nofunc(1)
-- rules: nofunc: - / -

(SELECT count(*) FROM t)
-- rules: count: common.aggregate.count / common.aggregate.count
```

## Rules of columns (bigquery)

```toml
[tool.sqlty]
dialect = "bigquery"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT NOT NULL, b TEXT);
CREATE VIEW v AS SELECT * FROM nope;
```

```sql
SELECT STRUCT(1 AS x).* FROM t
-- rules: *: - / -
```
