# SQL types apart from Python types

An expression keeps the type the server gives it even where Python spells two of them the same
way: `INT` and `BIGINT` are both `int`, and different types in Go. Checked against PostgreSQL 16.

`schema.sql`:

```sql
CREATE TABLE t (n INTEGER NOT NULL, x TEXT NOT NULL);
CREATE TABLE k (s SMALLINT, b BIGINT, f REAL, d DOUBLE PRECISION, u NUMERIC(8, 2), v VARCHAR(9), c CHAR(3), day DATE);
CREATE TABLE p (kind VARCHAR(9) NOT NULL CHECK (kind IN ('a', 'b')), net CIDR, at TIME, atz TIMETZ, span INTERVAL, bits BIT(3), vbits VARBIT(3), id OID);
```

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

## Integer literals

An integer literal is `INT`, `BIGINT` past 32 bits and `NUMERIC` past 64, its sign included.

```sql
SELECT 2147483647 AS a, 2147483648 AS b, 9223372036854775807 AS c, 9223372036854775808 AS d
-- columns: a: int (INT)
-- columns: b: int (BIGINT)
-- columns: c: int (BIGINT)
-- columns: d: decimal.Decimal (DECIMAL)

SELECT -2147483648 AS a, -2147483649 AS b, -9223372036854775808 AS c, 0x80000000 AS d
-- columns: a: int (INT)
-- columns: b: int (BIGINT)
-- columns: c: int (BIGINT)
-- columns: d: int (BIGINT)
```

Each sign flips the literal, so two of them leave it past 64 bits.

```sql
SELECT - -9223372036854775808 AS a, -(-5) AS b, -(5::bigint) AS c
-- columns: a: decimal.Decimal (DECIMAL)
-- columns: b: int (INT)
-- columns: c: int (BIGINT)
```

## Integer literals beside an integer type of another name

```sql
SELECT coalesce(1::oid, 1) AS a, coalesce(1, 1::oid) AS b, coalesce(1::smallint, 1) AS c
-- columns: a: int (OID)
-- columns: b: int (OID)
-- columns: c: int (INT)
```

## Expressions over a large literal

`SUM` of a `BIGINT` is `NUMERIC`, so the literal's type decides the Python type too.

```sql
SELECT n + 3000000000 AS a, COALESCE(n, 3000000000) AS b, ARRAY[3000000000] AS c, SUM(3000000000) OVER () AS d FROM t
-- columns: a: int (BIGINT)
-- columns: b: int (BIGINT)
-- columns: c: list[int] (ARRAY<BIGINT>)
-- columns: d: decimal.Decimal (DECIMAL)
```

## An expression of untyped NULLs is text

```sql
SELECT COALESCE(NULL, NULL) AS a, CASE WHEN n > 0 THEN NULL END AS b, GREATEST(NULL, NULL) AS c, MAX(NULL) OVER () AS d FROM t
-- columns: a: str | None (TEXT)
-- columns: b: str | None (TEXT)
-- columns: c: str | None (TEXT)
-- columns: d: str | None (TEXT)
```

## A text NULL meets another type

```python
# error: [rejected-query] "PostgreSQL has no operator INT = TEXT"
query = "--sql\nSELECT n = COALESCE(NULL, NULL) AS a FROM t"
```

## CASE with a text NULL

```python
# error: [rejected-query] "PostgreSQL cannot match CASE types INT and TEXT"
query = "--sql\nSELECT CASE WHEN n > 0 THEN 1 ELSE COALESCE(NULL, NULL) END AS a FROM t"
```

## Set operations resolve in pairs

`NULL UNION NULL` is text before the third branch is read, so an integer there does not match.

```python
# error: [unsupported-syntax] "set operation branches disagree on the type of column `a`"
query = "--sql\nSELECT NULL AS a UNION SELECT NULL UNION SELECT 1"
```

## Set operations whose pairs match

```sql
SELECT 1 AS a UNION SELECT NULL UNION SELECT NULL
-- columns: a: int | None (INT)

SELECT NULL AS a UNION (SELECT NULL UNION SELECT 1)
-- columns: a: int | None (INT)
```

## A subquery over an untyped constant is text

```sql
SELECT s.a, s.b, (SELECT NULL) AS c FROM (SELECT NULL AS a, 'x' AS b) s
-- columns: a: str | None (TEXT)
-- columns: b: typing.Literal['x'] (TEXT)
-- columns: c: str | None (TEXT)

WITH s AS (SELECT NULL AS a) SELECT a FROM s
-- columns: a: str | None (TEXT)

SELECT a FROM (VALUES (NULL), (NULL)) AS v(a)
-- columns: a: str | None (TEXT)
```

```python
# error: [rejected-query] "PostgreSQL has no operator INT = TEXT"
query = "--sql\nSELECT n = a AS same FROM t, (SELECT NULL AS a) s"
```

## NAME among other strings

`varchar` and `char` convert to `name` implicitly but not back. Between `name` and `text`, which
convert both ways, the first branch wins.

```sql
SELECT x::name AS a FROM t UNION ALL SELECT x::varchar FROM t
-- columns: a: str (NAME)

SELECT x::char(3) AS a FROM t UNION ALL SELECT x::name FROM t
-- columns: a: str (NAME)

SELECT x::name AS a FROM t UNION ALL SELECT x FROM t
-- columns: a: str (NAME)

SELECT x AS a FROM t UNION ALL SELECT x::name FROM t
-- columns: a: str (TEXT)
```

## NULLIF is the first operand of its `=`

An integer becomes `numeric` beside a `numeric` and `double precision` beside a float; two integers
or two floats compare as they are.

```sql
SELECT nullif(1, u) AS a, nullif(s, b) AS b, nullif(b, f) AS c, nullif(u, f) AS d, nullif(f, d) AS e FROM k
-- columns: a: decimal.Decimal | None (DECIMAL)
-- columns: b: int | None (SMALLINT)
-- columns: c: float | None (DOUBLE)
-- columns: d: float | None (DOUBLE)
-- columns: e: float | None (FLOAT)

SELECT nullif(v, 'x') AS a, nullif(c, c) AS b, nullif(c, v) AS c, nullif(v, c) AS d FROM k
-- columns: a: str | None (TEXT)
-- columns: b: str | None (CHAR(3))
-- columns: c: str | None (CHAR(3))
-- columns: d: str | None (CHAR)

SELECT nullif(NULL, day) AS a, nullif('x', NULL) AS b, nullif(NULL, NULL) AS c FROM k
-- columns: a: datetime.date | None (DATE)
-- columns: b: typing.Literal['x'] | None (TEXT)
-- columns: c: str | None (TEXT)

SELECT nullif(NULL, c) AS a, nullif(kind, '') AS b FROM k, p
-- columns: a: str | None (CHAR(3))
-- columns: b: typing.Literal['a', 'b'] | None (TEXT)

SELECT nullif(net, net) AS a, nullif(NULL, net) AS b, nullif(at, atz) AS c, nullif(at, span) AS d, nullif(bits, vbits) AS e, nullif(1, id) AS f FROM p
-- columns: a: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface | None (INET)
-- columns: b: ipaddress.IPv4Address | ipaddress.IPv6Address | ipaddress.IPv4Interface | ipaddress.IPv6Interface | None (INET)
-- columns: c: datetime.time | None (TIMETZ)
-- columns: d: datetime.timedelta | None (INTERVAL)
-- columns: e: str | None (VARBIT)
-- columns: f: int | None (OID)
```

## MOD of two numeric types

```sql
SELECT mod(1, 3000000000) AS a, mod(s, 1) AS b, mod(s, u) AS c, mod(b, s) AS d FROM k
-- columns: a: int (BIGINT)
-- columns: b: int | None (INT)
-- columns: c: decimal.Decimal | None (DECIMAL)
-- columns: d: int | None (BIGINT)
```

`MOD` takes no other type, and a window function gives an untyped `NULL` no type.

```python
# error: [unsupported-syntax] "is not typed"
query = "--sql\nSELECT mod(NULL, f) AS a FROM k"
```

```python
# error: [unsupported-syntax] "is not typed"
query = "--sql\nSELECT first_value(NULL) OVER () AS a FROM k"
```

## A table named like a type

A table's row has no Python type, even where a type has the table's name.

`schema.sql`:

```sql
CREATE TABLE date (day TEXT NOT NULL);
```

```sql
SELECT d.date FROM (SELECT date FROM date) AS d
-- columns: date: None (DATE)
```
