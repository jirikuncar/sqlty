# SQL's own syntax

`LIKE`, `AT TIME ZONE`, `EXTRACT` and the other forms with a grammar of their own take their
type, nullability and placeholder types from an inference rule, as functions do. A form that
stands for a function (`AT TIME ZONE` for `timezone`, `TRIM` for `trim`) uses that function's.

## PostgreSQL

```toml
[tool.sqlty]
dialect = "postgres"
```

`schema.sql`:

```sql
CREATE TABLE t (i INT NOT NULL, x TEXT, tx TEXT NOT NULL, ts TIMESTAMP NOT NULL, d DATE, n DECIMAL(5, 2) NOT NULL, tz TIMESTAMPTZ NOT NULL, tm TIME NOT NULL, bt BYTEA NOT NULL, ia INT[] NOT NULL);
```

```sql
SELECT ts AT TIME ZONE 'UTC' AS a, tz AT TIME ZONE 'UTC' AS b, d AT TIME ZONE 'UTC' AS c, tm AT TIME ZONE 'UTC' AS d, '2020-01-01' AT TIME ZONE 'UTC' AS e FROM t
-- rules: a: postgres.datetime.at-zone / postgres.datetime.at-zone
-- rules: b: postgres.datetime.at-zone / postgres.datetime.at-zone
-- rules: c: postgres.datetime.at-zone / postgres.datetime.at-zone
-- rules: d: postgres.datetime.at-zone / postgres.datetime.at-zone
-- rules: e: postgres.datetime.at-zone / postgres.datetime.at-zone
-- columns: a: datetime.datetime (TIMESTAMPTZ)
-- columns: b: datetime.datetime (TIMESTAMP)
-- columns: c: datetime.datetime | None (TIMESTAMP)
-- columns: d: datetime.time (TIMETZ)
-- columns: e: datetime.datetime (TIMESTAMP)

SELECT timezone('UTC', ts) AS a, timezone('UTC', d) AS b, timezone(ts) AS c, timezone('UTC', i) AS d FROM t
-- rules: a: postgres.datetime.at-zone / postgres.datetime.at-zone
-- rules: b: postgres.datetime.at-zone / postgres.datetime.at-zone
-- rules: c: postgres.datetime.at-local / postgres.datetime.at-local
-- rules: d: - / -
-- columns: a: datetime.datetime (TIMESTAMPTZ)
-- columns: b: datetime.datetime | None (TIMESTAMP)
-- columns: c: datetime.datetime (TIMESTAMPTZ)
-- columns: d: None (None)

-- `FOR` alone starts at the first character, so the part is never NULL.
SELECT substring(tx for $1) AS a, substring(bt for $2) AS b, substring(tx for 3) AS c FROM t
-- columns: a: str (TEXT)
-- columns: b: bytes (VARBINARY)
-- columns: c: str (TEXT)

SELECT tx LIKE 'a%' AS a, x ILIKE 'a%' AS b, tx SIMILAR TO 'a' AS c, bt LIKE '\\x00' AS d FROM t
-- rules: a: common.syntax.pattern / common.syntax.pattern
-- rules: b: common.syntax.pattern / common.syntax.pattern
-- rules: c: common.syntax.pattern / common.syntax.pattern
-- rules: d: postgres.syntax.pattern-bytea / postgres.syntax.pattern-bytea
-- columns: a: bool (BOOLEAN)
-- columns: b: bool | None (BOOLEAN)
-- columns: c: bool (BOOLEAN)
-- columns: d: bool (BOOLEAN)

SELECT i BETWEEN 1 AND 2 AS a, i IN (1, 2) AS b, i = ANY(ia) AS c, i = ALL(ia) AS d FROM t
-- rules: a: common.syntax.membership / common.syntax.membership
-- rules: b: common.syntax.membership / common.syntax.membership
-- rules: c: common.syntax.membership / common.syntax.membership
-- rules: d: common.syntax.membership / common.syntax.membership
-- columns: a: bool (BOOLEAN)
-- columns: b: bool (BOOLEAN)
-- columns: c: bool | None (BOOLEAN)
-- columns: d: bool | None (BOOLEAN)

SELECT x IS NULL AS a, EXISTS (SELECT 1) AS b, x IS DISTINCT FROM tx AS c, NOT x IS NULL AS d FROM t
-- rules: a: common.syntax.test / common.syntax.test
-- rules: b: common.syntax.test / common.syntax.test
-- rules: c: common.syntax.test / common.syntax.test
-- rules: d: common.syntax.not / common.syntax.not
-- columns: a: bool (BOOLEAN)
-- columns: b: bool (BOOLEAN)
-- columns: c: bool (BOOLEAN)
-- columns: d: bool (BOOLEAN)

SELECT x IS JSON AS a, tx IS NORMALIZED AS b, INTERVAL '1 day' AS c, (i, tx) AS d FROM t
-- rules: a: common.syntax.form / common.syntax.form
-- rules: b: common.syntax.form / common.syntax.form
-- rules: c: common.syntax.interval / common.syntax.interval
-- rules: d: postgres.syntax.row / postgres.syntax.row
-- columns: a: bool | None (BOOLEAN)
-- columns: b: bool (BOOLEAN)
-- columns: c: datetime.timedelta (INTERVAL)
-- columns: d: tuple[typing.Any, ...] (RECORD)

SELECT extract(year from d) AS a, ceil(n) AS b, floor(i) AS c FROM t
-- rules: a: postgres.syntax.extract / postgres.syntax.extract
-- rules: b: postgres.math.real / postgres.math.real
-- rules: c: postgres.math.real / postgres.math.real
-- columns: a: decimal.Decimal | None (DECIMAL)
-- columns: b: decimal.Decimal (DECIMAL)
-- columns: c: float (DOUBLE)

SELECT position('a' in tx) AS a, position('\\x00' in bt) AS b, overlay(tx placing 'a' from 1) AS c, trim(x) AS d FROM t
-- rules: a: common.string.int / common.string.int
-- rules: b: postgres.string.position-bytea / postgres.string.position-bytea
-- rules: c: postgres.string.string / postgres.string.string
-- rules: d: postgres.string.string / postgres.string.string
-- columns: a: int (INT)
-- columns: b: int (INT)
-- columns: c: str (TEXT)
-- columns: d: str | None (TEXT)

SELECT substring(tx from 1 for 2) AS a, substring(tx from 'a+') AS b, substring(bt from 1) AS c, substring(tx for 2) AS d FROM t
-- rules: a: postgres.string.string / postgres.string.string
-- rules: b: postgres.string.substring-pattern / postgres.string.substring-pattern
-- rules: c: postgres.string.string / postgres.string.string
-- rules: d: postgres.string.string / postgres.string.string
-- columns: a: str (TEXT)
-- columns: b: str | None (TEXT)
-- columns: c: bytes (VARBINARY)
-- columns: d: str (TEXT)
```

## CockroachDB

```toml
[tool.sqlty]
dialect = "cockroachdb"
```

`schema.sql`:

```sql
CREATE TABLE t (i INT NOT NULL, x TEXT, tx TEXT NOT NULL, ts TIMESTAMP NOT NULL, d DATE, n DECIMAL(5, 2) NOT NULL);
```

```sql
SELECT extract(year from d) AS a, ts AT TIME ZONE 'UTC' AS b FROM t
-- rules: a: cockroachdb.syntax.extract / cockroachdb.syntax.extract
-- rules: b: postgres.datetime.at-zone / postgres.datetime.at-zone
-- columns: a: float | None (DOUBLE)
-- columns: b: datetime.datetime (TIMESTAMPTZ)
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

`schema.sql`:

```sql
CREATE TABLE t (i INT NOT NULL, x TEXT, tx TEXT NOT NULL, ts DATETIME NOT NULL, d DATE, n DECIMAL(5, 2) NOT NULL, j JSON NOT NULL, FULLTEXT (x));
```

```sql
SELECT extract(YEAR FROM d) AS a, _utf8mb4'a' AS b, _binary'a' AS c, position('a' IN tx) AS d FROM t
-- rules: a: mysql.syntax.extract / mysql.syntax.extract
-- rules: b: mysql.syntax.introducer / mysql.syntax.introducer
-- rules: c: mysql.syntax.binary-introducer / mysql.syntax.binary-introducer
-- rules: d: mysql.string.bigint-2 / mysql.string.bigint-2
-- columns: a: int | None (BIGINT)
-- columns: b: str (TEXT)
-- columns: c: bytes (VARBINARY)
-- columns: d: int (BIGINT)

SELECT MATCH (x) AGAINST ('a') AS a, ceil(n) AS b, trim(x) AS c FROM t
-- rules: a: common.syntax.match-against / common.syntax.match-against
-- rules: b: mysql.math.integral / mysql.math.integral
-- rules: c: common.string.part / common.string.part
-- columns: a: float (DOUBLE)
-- columns: b: int (BIGINT)
-- columns: c: str | None (TEXT)

SELECT i MEMBER OF (j) AS a, tx RLIKE 'a' AS b FROM t
-- rules: a: common.syntax.member-of / common.syntax.member-of
-- rules: b: common.syntax.pattern / common.syntax.pattern
-- columns: a: bool (BOOLEAN)
-- columns: b: bool (BOOLEAN)
```

## SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
```

`schema.sql`:

```sql
CREATE TABLE t (i INT NOT NULL, x TEXT, tx TEXT NOT NULL, ts TIMESTAMP NOT NULL, d DATE, n DECIMAL(5, 2) NOT NULL);
```

```sql
SELECT trim(x) AS a, ceil(i) AS b, ceil(n) AS c, tx LIKE 'a' AS d FROM t
-- rules: a: sqlite.string.trim / sqlite.string.trim
-- rules: b: sqlite.math.argument-type / sqlite.math.argument-type
-- rules: c: sqlite.math.rounded / sqlite.math.rounded
-- rules: d: common.syntax.pattern / common.syntax.pattern
-- columns: a: str | None (TEXT)
-- columns: b: int (INT)
-- columns: c: float (DECIMAL)
-- columns: d: int (BOOLEAN)
```

## DuckDB

```toml
[tool.sqlty]
dialect = "duckdb"
```

`schema.sql`:

```sql
CREATE TABLE t (i INT NOT NULL, x TEXT, tx TEXT NOT NULL, ts TIMESTAMP NOT NULL, d DATE, n DECIMAL(5, 2) NOT NULL, tz TIMESTAMPTZ NOT NULL);
```

```sql
SELECT extract(year FROM d) AS a, extract(epoch FROM d) AS b, position('a' IN tx) AS c, (i, tx) AS d FROM t
-- rules: a: duckdb.datetime.extract / duckdb.datetime.extract
-- rules: b: duckdb.datetime.extract-fraction / duckdb.datetime.extract-fraction
-- rules: c: duckdb.scalar.position / duckdb.scalar.position
-- rules: d: common.syntax.tuple / common.syntax.tuple
-- columns: a: int | None (BIGINT)
-- columns: b: float | None (DOUBLE)
-- columns: c: int (BIGINT)
-- columns: d: None (None)

SELECT ts AT TIME ZONE 'UTC' AS a, tz AT TIME ZONE 'UTC' AS b, d AT TIME ZONE 'UTC' AS c, timezone('UTC', ts) AS d, floor(n) AS e FROM t
-- rules: a: duckdb.datetime.at-zone / duckdb.datetime.at-zone
-- rules: b: duckdb.datetime.at-zone / duckdb.datetime.at-zone
-- rules: c: duckdb.datetime.at-zone / duckdb.datetime.at-zone
-- rules: d: duckdb.datetime.at-zone / duckdb.datetime.at-zone
-- rules: e: common.math.rounded / common.math.rounded
-- columns: a: datetime.datetime (TIMESTAMPTZ)
-- columns: b: datetime.datetime (TIMESTAMP)
-- columns: c: datetime.datetime | None (TIMESTAMPTZ)
-- columns: d: datetime.datetime (TIMESTAMPTZ)
-- columns: e: decimal.Decimal (DECIMAL)
```

## ClickHouse

```toml
[tool.sqlty]
dialect = "clickhouse"
```

`schema.sql`:

```sql
CREATE TABLE t (i INT NOT NULL, x TEXT, tx TEXT NOT NULL, ts TIMESTAMP NOT NULL, d DATE, n DECIMAL(5, 2) NOT NULL);
```

```sql
SELECT extract(month FROM d) AS a, extract(year FROM d) AS b, extract(epoch FROM d) AS c, extract(century FROM d) AS d, extract(timezone_hour FROM ts) AS e FROM t
-- rules: a: clickhouse.syntax.extract-byte / clickhouse.syntax.extract-byte
-- rules: b: clickhouse.syntax.extract-short / clickhouse.syntax.extract-short
-- rules: c: clickhouse.syntax.extract-fraction / clickhouse.syntax.extract-fraction
-- rules: d: clickhouse.syntax.extract-long / clickhouse.syntax.extract-long
-- rules: e: clickhouse.syntax.extract-zone-hour / clickhouse.syntax.extract-zone-hour
-- columns: a: int | None (UTINYINT)
-- columns: b: int | None (USMALLINT)
-- columns: c: int | None (UINT)
-- columns: d: int | None (BIGINT)
-- columns: e: int (INT)
```
