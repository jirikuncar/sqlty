# Nullability: MySQL, SQLite and DuckDB expressions

The rules that do not depend on PostgreSQL syntax hold in every dialect; the ones
that differ follow each database.

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

`schema.sql`:

```sql
CREATE TABLE users (
    id INT NOT NULL PRIMARY KEY,
    name VARCHAR(50) NOT NULL,
    nick VARCHAR(50),
    age INT
);
```

`IFNULL` and `COALESCE` take the first non-null argument.

```sql
SELECT CAST(ifnull(nick, name) AS CHAR), CAST(ifnull(nick, nick) AS CHAR), coalesce(age, 0) FROM users
-- inferred: tuple[str, str | None, int]

-- `CONCAT`, `GREATEST` and `LEAST` are NULL when any argument is, unlike in PostgreSQL.
SELECT CAST(concat(name, nick) AS CHAR), CAST(concat(name, name) AS CHAR), CAST(greatest(age, 1) AS SIGNED) FROM users
-- inferred: tuple[str | None, str, int | None]

-- `IF` is NULL when a branch can be.
SELECT CAST(if(age > 18, name, nick) AS CHAR), CAST(if(age > 18, name, 'minor') AS CHAR) FROM users
-- inferred: tuple[str | None, str]

-- Aggregates follow the same rules as in PostgreSQL.
SELECT count(*), max(id), max(age) FROM users
-- inferred: tuple[int, int | None, int | None]

SELECT name, max(id), max(age) FROM users GROUP BY name
-- inferred: tuple[str, int, int | None]
```

### Division and modulo by zero are NULL

PostgreSQL raises an error on a division by zero. MySQL and SQLite return NULL, so the
result is optional even for NOT NULL operands, unless the divisor is a non-zero literal.

`schema.sql`:

```sql
CREATE TABLE m (id INT NOT NULL PRIMARY KEY, x INT NOT NULL, y INT NOT NULL);
```

```sql
SELECT x / y, x % y, x / 2, x % 2, id + y FROM m
-- inferred: tuple[decimal.Decimal | None, int | None, decimal.Decimal, int, int]
```

### Date arithmetic and casts to dates can be NULL

MySQL gives NULL for a date moved out of its range (`DATE '9999-12-31' + INTERVAL 1 DAY`)
and for a value that does not read as a date or time (`CAST('abc' AS DATE)`). A cast of a
value that is already a date or time cannot fail.

`schema.sql`:

```sql
CREATE TABLE e (d DATE NOT NULL, ts DATETIME NOT NULL, s VARCHAR(10) NOT NULL, n INT NOT NULL);
```

```sql
SELECT d + INTERVAL 1 DAY AS a, ts - INTERVAL 1 HOUR AS b, TIMESTAMPADD(DAY, 1, d) AS c, CAST(s AS DATE) AS f, CAST(n AS YEAR) AS g, CONVERT(s, DATETIME) AS h, CAST(ts AS DATE) AS i, CAST(d AS DATETIME) AS j FROM e
-- columns: a: datetime.date | None (DATE)
-- columns: b: datetime.datetime | None (DATETIME)
-- columns: c: datetime.date | None (DATE)
-- columns: f: datetime.date | None (DATE)
-- columns: g: int | None (YEAR)
-- columns: h: datetime.datetime | None (DATETIME)
-- columns: i: datetime.date (DATE)
-- columns: j: datetime.datetime (DATETIME)
```

`IS NULL` matches a zero date in a `NOT NULL` date column, so it does not make the column
`None` there.

```sql
SELECT d FROM e WHERE d IS NULL
-- inferred: tuple[datetime.date]
```

### WITH ROLLUP nulls the grouping columns

`schema.sql`:

```sql
CREATE TABLE sales (id INT NOT NULL PRIMARY KEY, region VARCHAR(20) NOT NULL, amount INT NOT NULL);
```

```sql
SELECT CAST(region AS CHAR), count(*), sum(amount) FROM sales GROUP BY region WITH ROLLUP
-- inferred: tuple[str | None, int, decimal.Decimal | None]
```

## SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
```

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    nick TEXT,
    age INTEGER
);
```

```sql
SELECT CAST(ifnull(nick, name) AS TEXT), coalesce(nick, name), CAST(iif(age > 18, name, nick) AS TEXT) FROM users
-- inferred: tuple[str, str, str | None]
```

The two-argument `MIN` and `MAX` are scalar functions, NULL when an argument is; with one
argument they aggregate.

```sql
SELECT max(age, 18), max(id, 1), max(id) FROM users
-- inferred: tuple[int | None, int, int | None]

SELECT name, max(age), max(id) FROM users GROUP BY name
-- inferred: tuple[str, int | None, int]

-- A cast keeps the nullability of what it casts. A scalar subquery with no row is NULL.
SELECT (SELECT nick FROM users u WHERE u.id = users.id + 1), (SELECT count(*) FROM users) FROM users
-- inferred: tuple[str | None, int]
```

### Division and modulo by zero are NULL

SQLite also returns NULL, and its integer division stays an integer.

`schema.sql`:

```sql
CREATE TABLE m (id INTEGER NOT NULL PRIMARY KEY, x INTEGER NOT NULL, y INTEGER NOT NULL);
```

```sql
SELECT x / y, x % y, x / 2, x % 2 FROM m
-- inferred: tuple[int | None, int | None, int, int]
```

### Only an INTEGER PRIMARY KEY is never NULL

SQLite lets a PRIMARY KEY column hold NULL, unless it is declared NOT NULL, the table is
`WITHOUT ROWID` or `STRICT`, or it is the sole column of type `INTEGER`, which is the rowid.

`schema.sql`:

```sql
CREATE TABLE rowid_key (id INTEGER PRIMARY KEY);
CREATE TABLE text_key (code TEXT PRIMARY KEY);
CREATE TABLE int_key (n INT PRIMARY KEY);
CREATE TABLE declared_key (code TEXT NOT NULL PRIMARY KEY);
CREATE TABLE table_key (a INTEGER, b INTEGER, c INTEGER, PRIMARY KEY (a, b));
CREATE TABLE single_key (a INTEGER, PRIMARY KEY (a));
CREATE TABLE no_rowid (code TEXT PRIMARY KEY) WITHOUT ROWID;
CREATE TABLE strict_key (code TEXT PRIMARY KEY) STRICT;
CREATE TABLE both_options (code TEXT PRIMARY KEY, note TEXT) STRICT, WITHOUT ROWID;
```

```sql
SELECT id FROM rowid_key
-- inferred: tuple[int]

SELECT code FROM text_key
-- inferred: tuple[str | None]

-- `INT` is not the rowid alias.
SELECT n FROM int_key
-- inferred: tuple[int | None]

SELECT code FROM declared_key
-- inferred: tuple[str]

SELECT a, b, c FROM table_key
-- inferred: tuple[int | None, int | None, int | None]

SELECT a FROM single_key
-- inferred: tuple[int]

SELECT code FROM no_rowid
-- inferred: tuple[str]

-- Both options may be given, separated by a comma.
SELECT * FROM both_options
-- inferred: tuple[str, str | None]

SELECT code FROM strict_key
-- inferred: tuple[str]
```

## Math functions outside their domain are NULL in MySQL and SQLite

PostgreSQL raises an error for `sqrt(-1)` or `ln(0)`. MySQL and SQLite return NULL, so
these calls are optional even for a NOT NULL argument. SQLite's `pow` is NULL where the
result is not a number, such as `pow(-8, 0.5)`.

`schema.sql`:

```sql
CREATE TABLE m (x DOUBLE NOT NULL);
```

### MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT SQRT(x), LN(x), LOG(x), LOG(2, x), LOG2(x), LOG10(x), ACOS(x), ASIN(x), ATAN(x), POW(x, 2) FROM m
-- inferred: tuple[float | None, float | None, float | None, float | None, float | None, float | None, float | None, float | None, float, float]
```

### SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
```

```sql
SELECT sqrt(x), ln(x), log(x), log(2, x), log2(x), log10(x), acos(x), asin(x), atan(x), pow(x, 2) FROM m
-- inferred: tuple[float | None, float | None, float | None, float | None, float | None, float | None, float | None, float | None, float, float | None]
```

## DuckDB functions of TIMESTAMPTZ are NULL only for a NULL argument

`to_timestamp` and `generate_series` over `TIMESTAMPTZ` return NULL only when an argument is.

```toml
[tool.sqlty]
dialect = "duckdb"
```

`schema.sql`:

```sql
CREATE TABLE t (epoch DOUBLE NOT NULL, maybe DOUBLE, at TIMESTAMPTZ NOT NULL);
```

```sql
SELECT to_timestamp(epoch) AS a, to_timestamp(maybe) AS b, generate_series(at, at, INTERVAL 1 DAY) AS c FROM t
-- inferred: tuple[datetime.datetime, datetime.datetime | None, list[datetime.datetime]]

-- `generate_series` gives one list in DuckDB, not a row per value.
SELECT (SELECT generate_series(1, 3)) AS one, (SELECT unnest([1, 2]) LIMIT 1) AS first
-- columns: one: list[int] (ARRAY<BIGINT>)
-- columns: first: None (None)
```

## DuckDB aggregates are NULL over no rows

Every aggregate a rule names is one, whatever its name means in another dialect. `kurtosis`
and `skewness` are also NULL over too few rows.

```toml
[tool.sqlty]
dialect = "duckdb"
```

`schema.sql`:

```sql
CREATE TABLE t (k INTEGER NOT NULL, x DOUBLE NOT NULL, b BOOLEAN NOT NULL);
```

```sql
SELECT mean(x) AS m, product(x) AS p, first(CAST(k AS DECIMAL)) AS f, count_if(b) AS c, sem(x) AS s FROM t
-- columns: m: float | None (DOUBLE)
-- columns: p: float | None (DOUBLE)
-- columns: f: decimal.Decimal | None (DECIMAL)
-- columns: c: int | None (INT128)
-- columns: s: float | None (DOUBLE)

SELECT k, mean(x) AS m, kurtosis(x) AS w, skewness(x) AS s FROM t GROUP BY k
-- columns: k: int (INT)
-- columns: m: float (DOUBLE)
-- columns: w: float | None (DOUBLE)
-- columns: s: float | None (DOUBLE)
```

## DuckDB aggregates that return one of the values, or a list of them

`max(x, n)` is the list of the `n` greatest values, not the greater of two.

```toml
[tool.sqlty]
dialect = "duckdb"
```

`schema.sql`:

```sql
CREATE TABLE t (i INTEGER NOT NULL, r REAL NOT NULL, n DECIMAL(10, 2) NOT NULL, d DATE NOT NULL, ts TIMESTAMP NOT NULL);
```

```sql
SELECT max(i, 2) AS a, min(d, 3) AS b, max(i) AS c, first(i) AS d, last(d) AS e, arbitrary(n) AS f, any_value(ts) AS g, sum(r) AS h FROM t
-- columns: a: list[int] | None (ARRAY<INT>)
-- columns: b: list[datetime.date] | None (ARRAY<DATE>)
-- columns: c: int | None (INT)
-- columns: d: int | None (INT)
-- columns: e: datetime.date | None (DATE)
-- columns: f: decimal.Decimal | None (DECIMAL(10, 2))
-- columns: g: datetime.datetime | None (TIMESTAMP)
-- columns: h: float | None (DOUBLE)
-- rules: a: duckdb.aggregate.min-max-list / duckdb.aggregate.min-max-list
-- rules: b: duckdb.aggregate.min-max-list / duckdb.aggregate.min-max-list
-- rules: c: duckdb.aggregate.min-max / duckdb.aggregate.min-max
-- rules: d: duckdb.aggregate.one-value / duckdb.aggregate.one-value
-- rules: e: duckdb.aggregate.one-value / duckdb.aggregate.one-value
-- rules: f: duckdb.aggregate.one-value / duckdb.aggregate.one-value
-- rules: g: duckdb.aggregate.one-value / duckdb.aggregate.one-value
-- rules: h: duckdb.aggregate.sum-floats / duckdb.aggregate.sum-floats

SELECT i, max(r, 2) AS a, first(d) AS b FROM t GROUP BY i
-- columns: i: int (INT)
-- columns: a: list[float] (ARRAY<FLOAT>)
-- columns: b: datetime.date (DATE)

SELECT percentile_cont(0.5) WITHIN GROUP (ORDER BY i) AS a, percentile_cont(0.5) WITHIN GROUP (ORDER BY n) AS b, percentile_cont(0.5) WITHIN GROUP (ORDER BY d) AS c, percentile_cont(0.5) WITHIN GROUP (ORDER BY ts) AS d, percentile_cont([0.2, 0.5]) WITHIN GROUP (ORDER BY d) AS e FROM t
-- columns: a: float | None (DOUBLE)
-- columns: b: decimal.Decimal | None (DECIMAL(10, 2))
-- columns: c: datetime.datetime | None (TIMESTAMP)
-- columns: d: datetime.datetime | None (TIMESTAMP)
-- columns: e: list[datetime.datetime] | None (ARRAY<TIMESTAMP>)
```

## A name another dialect aggregates is a plain function

`schema.sql`:

```sql
CREATE TABLE t (k INTEGER NOT NULL);
CREATE FUNCTION product(x INTEGER) RETURNS INTEGER STRICT LANGUAGE sql AS 'SELECT x';
```

```python
from sqlty import SQL

# error:
q = SQL[tuple[int, int]]("--sql\nSELECT k, product(k) FROM t")
```
