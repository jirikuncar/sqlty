# Type syntax across dialects

How `CAST` targets, schema column types and driver placeholders read in each dialect. A type the dialect does not spell, or one the query cannot give, infers nothing.

## Cast targets

### Casts in postgres

```toml
[tool.sqlty]
dialect = "postgres"
```

```sql
SELECT x::ARRAY FROM t
-- inferred: None

SELECT x::INT[3], y::TEXT[2][2], z::INT ARRAY[3] FROM t
-- inferred: tuple[list[int], list[list[str]], list[int]]

SELECT (x::INT[])[1] FROM t
-- inferred: tuple[int | None]

SELECT x::INT[y] FROM t
-- inferred: None

SELECT x::INT[1+1] FROM t
-- inferred: None

SELECT x::INT ARRAY, y::TEXT FROM t
-- inferred: tuple[list[int], str]

SELECT "CAST"(x), "LENGTH"(y), LENGTH(z) FROM t
-- inferred: None

SELECT CAST(x AS SET('a')) FROM t
-- inferred: None

SELECT CAST(x AS TIMESTAMP WITHOUT TIME ZONE) FROM t
-- inferred: tuple[datetime.datetime]

SELECT CAST(x AS BOOL) FROM t
-- inferred: tuple[bool]

SELECT CAST(x AS FLOAT(10)) FROM t
-- inferred: tuple[float]

SELECT CAST(x AS FLOAT(53)) FROM t
-- inferred: tuple[float]

SELECT CAST(x AS ROW(a INT, b TEXT)) FROM t
-- inferred: tuple[tuple[int, str]]

SELECT CAST(x AS MAP(TEXT, INT)) FROM t
-- inferred: tuple[dict[str, int]]

SELECT CAST(x AS STRUCT(a INT)) FROM t
-- inferred: tuple[dict[str, int]]

SELECT CAST(x AS UNION(a INT)) FROM t
-- inferred: tuple[int]

SELECT CAST(x AS MAP(TEXT)) FROM t
-- inferred: None

SELECT CAST(x AS INT4RANGE) FROM t
-- inferred: None

SELECT CAST(x AS INTERVAL) FROM t
-- inferred: tuple[datetime.timedelta]

MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE RETURNING merge_action(), t.id::INT
-- inferred: tuple[str, int]

MERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE
-- inferred: None
```

### Casts in mysql

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT CAST(x AS ARRAY) FROM t
-- inferred: None

SELECT CAST(x AS INT[]) FROM t
-- inferred: None

SELECT CAST(x AS UNSIGNED ARRAY) FROM t
-- inferred: tuple[list[int]]

SELECT CAST(x AS UNSIGNED INTEGER) FROM t
-- inferred: tuple[int]

SELECT CAST(x AS INT3), CAST(y AS MIDDLEINT) FROM t
-- inferred: tuple[int, int]

SELECT CAST(x AS INT SIGNED), CAST(y AS FLOAT UNSIGNED) FROM t
-- inferred: tuple[int, float]

SELECT CAST(x AS POINT) FROM t
-- inferred: tuple[bytes]

SELECT CAST(x AS DEC(8,3) UNSIGNED) FROM t
-- inferred: tuple[decimal.Decimal]

SELECT CAST(x AS NUMERIC(8,3) UNSIGNED) FROM t
-- inferred: None

SELECT CAST(x AS FIXED UNSIGNED) FROM t
-- inferred: None

SELECT CAST(x AS INT ZEROFILL) FROM t
-- inferred: tuple[int]
```

### Casts in sqlite

```toml
[tool.sqlty]
dialect = "sqlite"
```

```sql
SELECT CAST(x AS SIGNED INTEGER) FROM t
-- inferred: None

SELECT CAST(x AS SOMEBLOB) FROM t
-- inferred: tuple[bytes]

SELECT CAST(x AS FLOATING) FROM t
-- inferred: tuple[float]
```

### Casts in clickhouse

```toml
[tool.sqlty]
dialect = "clickhouse"
```

```sql
SELECT CAST(x AS UInt8) FROM t
-- inferred: tuple[int]

SELECT CAST(x AS UInt16) FROM t
-- inferred: tuple[int]

SELECT CAST(x AS UInt32) FROM t
-- inferred: tuple[int]

SELECT CAST(x AS Tuple(a Array(Int32))) FROM t
-- inferred: tuple[tuple[list[int]]]

SELECT CAST(x AS Array(Int32)) FROM t
-- inferred: tuple[list[int]]

SELECT CAST(x AS Nullable(String)) FROM t
-- inferred: tuple[str]

SELECT CAST(x AS LowCardinality(String)) FROM t
-- inferred: tuple[str]

SELECT CAST(x AS Tuple(a Int32, b String)) FROM t
-- inferred: tuple[tuple[int, str]]

SELECT CAST(x AS Tuple(Int32, String)) FROM t
-- inferred: tuple[tuple[int, str]]

SELECT CAST(x AS Map(String, Int64)) FROM t
-- inferred: tuple[dict[str, int]]

SELECT CAST(x AS Nested(a Int32)) FROM t
-- inferred: None
```

### Casts in duckdb

```toml
[tool.sqlty]
dialect = "duckdb"
```

```sql
SELECT CAST(x AS UHUGEINT) FROM t
-- inferred: tuple[int]

SELECT CAST(x AS STRUCT(a INTEGER, b BIGINT)) FROM t
-- inferred: tuple[dict[str, int]]

SELECT CAST(x AS STRUCT(a TABLE(b INT))) FROM t
-- inferred: tuple[dict[str, typing.Any]]

SELECT CAST(x AS STRUCT(a INTEGER[])) FROM t
-- inferred: tuple[dict[str, list[int]]]

SELECT CAST(x AS STRUCT(a INTEGER[3])) FROM t
-- inferred: tuple[dict[str, tuple[int, ...]]]

SELECT CAST(x AS MAP(VARCHAR, ARRAY)) FROM t
-- inferred: tuple[dict[str, list]]

SELECT CAST(x AS STRUCT(a INTEGER ARRAY)) FROM t
-- inferred: tuple[dict[str, list[int]]]

SELECT CAST(x AS INTEGER[3]) FROM t
-- inferred: tuple[tuple[int, ...]]

SELECT CAST(x AS UNION(a INTEGER, b VARCHAR)) FROM t
-- inferred: tuple[int | str]

SELECT CAST(x AS MAP(VARCHAR, INTEGER)) FROM t
-- inferred: tuple[dict[str, int]]

SELECT CAST(x AS MAP(INTEGER[], INTEGER)) FROM t
-- inferred: None

SELECT CAST(x AS STRUCT()) FROM t
-- inferred: None

SELECT CAST(x AS UNION(a INTEGER, b WHATEVER)) FROM t
-- inferred: None

SELECT CAST(x AS STRUCT(a WHATEVER)) FROM t
-- inferred: tuple[dict[str, typing.Any]]

SELECT CAST(x AS WHATEVER[3]) FROM t
-- inferred: tuple[tuple[typing.Any, ...]]
```

### Casts in generic

```toml
[tool.sqlty]
dialect = "generic"
```

```sql
SELECT CAST(x AS BINARY LARGE OBJECT) FROM t
-- inferred: tuple[bytes]

SELECT CAST(x AS TABLE(a INT)) FROM t
-- inferred: None
```

### Casts in bigquery

```toml
[tool.sqlty]
dialect = "bigquery"
```

```sql
SELECT CAST(x AS STRUCT<a ANY TYPE>) FROM t
-- inferred: tuple[dict[str, typing.Any]]

SELECT CAST(x AS STRUCT<a ARRAY<INT64>>) FROM t
-- inferred: tuple[dict[str, list[int]]]

SELECT CAST(x AS STRUCT<a INT64, b STRING>) FROM t
-- inferred: tuple[dict[str, int | str]]

SELECT CAST(x AS STRUCT<INT64, STRING>) FROM t
-- inferred: tuple[dict[str, int | str]]

SELECT CAST(x AS ARRAY<STRUCT<a INT64>>) FROM t
-- inferred: tuple[list[dict[str, int]]]
```

### Casts in snowflake

```toml
[tool.sqlty]
dialect = "snowflake"
```

```sql
SELECT CAST(x AS ARRAY) FROM t
-- inferred: tuple[list]

SELECT CAST(x AS OBJECT) FROM t
-- inferred: None
```

### Casts in databricks

```toml
[tool.sqlty]
dialect = "databricks"
```

```sql
SELECT CAST(x AS STRUCT<a: ARRAY<INT>>) FROM t
-- inferred: tuple[dict[str, list[int]]]
```

### Casts in hive

```toml
[tool.sqlty]
dialect = "hive"
```

```sql
SELECT CAST(x AS MAP<STRING, INT>) FROM t
-- inferred: tuple[dict[str, int]]
```

## Schema column types

### Column types in mysql

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t0 (
    c0 INT3,
    c1 MIDDLEINT,
    c2 INT8,
    c3 INT(11) SIGNED,
    c4 BIGINT(20) UNSIGNED,
    c5 FLOAT UNSIGNED
);
CREATE TABLE t1 (
    c0 YEAR,
    c1 BIT(8),
    c2 DATETIME(6),
    c3 TIMESTAMP,
    c4 ENUM('a'),
    c5 SET('a'),
    c6 JSON,
    c7 LONGBLOB,
    c8 TINYTEXT,
    c9 POINT
);
CREATE TABLE t2 (
    c0 INT,
    c1 INT3 UNSIGNED
);
CREATE TABLE t3 (
    c0 INT(5) ZEROFILL,
    c1 VARCHAR(3) COLLATE utf8mb4_bin
);
```

```sql
SELECT * FROM t0
-- columns: c0: int | None (MEDIUMINT)
-- columns: c1: int | None (MEDIUMINT)
-- columns: c2: int | None (BIGINT)
-- columns: c3: int | None (INT(11))
-- columns: c4: int | None (UBIGINT(20))
-- columns: c5: float | None (UDOUBLE)

SELECT * FROM t1
-- columns: c0: int | None (YEAR)
-- columns: c1: bytes | None (BIT(8))
-- columns: c2: datetime.datetime | None (DATETIME(6))
-- columns: c3: datetime.datetime | None (TIMESTAMPTZ)
-- columns: c4: typing.Literal['a'] | None (ENUM('a'))
-- columns: c5: str | None (SET('a'))
-- columns: c6: typing.Any (JSON)
-- columns: c7: bytes | None (BLOB)
-- columns: c8: str | None (TEXT)
-- columns: c9: bytes | None (POINT)

SELECT * FROM t2
-- columns: c0: int | None (INT)
-- columns: c1: int | None (UMEDIUMINT)

SELECT * FROM t3
-- columns: c0: int | None (UINT(5))
-- columns: c1: str | None (VARCHAR(3))
```

### Column types in sqlite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t0 (
    c0 INT8,
    c1 INT
);
```

```sql
SELECT * FROM t0
-- columns: c0: int | None (BIGINT)
-- columns: c1: int | None (INT)
```

### Column types in databricks

```toml
[tool.sqlty]
dialect = "databricks"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t0 (
    c0 STRING COLLATE UTF8_LCASE
);
```

```sql
SELECT * FROM t0
-- columns: c0: str | None (TEXT)
```

### Column types in postgres

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t0 (
    c0 INT[3][3],
    c1 INT ARRAY[4],
    c2 TEXT[]
);
CREATE TABLE t1 (
    c0 INT ARRAY,
    c1 INT
);
```

```sql
SELECT * FROM t0
-- columns: c0: list[list[int]] | None (ARRAY<ARRAY<INT>[3]>[3])
-- columns: c1: list[int] | None (ARRAY<INT>[4])
-- columns: c2: list[str] | None (ARRAY<TEXT>)

SELECT * FROM t1
-- columns: c0: list[int] | None (ARRAY<INT>)
-- columns: c1: int | None (INT)
```

### A MySQL-only column in PostgreSQL

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT, b SET('x'));
```

```sql
SELECT a FROM t
-- inferred: None
```

### A MySQL-only column in SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT, b SET('x'));
```

```sql
SELECT a FROM t
-- inferred: None
```

## Driver placeholders

### Placeholders in postgres

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```sql
SELECT id FROM users WHERE name = %b AND id = %(n)t
-- inferred: tuple[int]

SELECT id FROM users WHERE id = %(a-b)s
-- inferred: tuple[int]

SELECT id, 5 %% 2 FROM users WHERE name LIKE 'a%%'
-- inferred: tuple[int, int]

SELECT $$it's %s$$::TEXT, id FROM users WHERE id = %s
-- inferred: tuple[str, int]

SELECT E'it''s %s'::TEXT, id FROM users WHERE id = %s
-- inferred: tuple[str, int]
```

### Placeholders in sqlite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```sql
SELECT id FROM users WHERE id = %s
-- inferred: tuple[int]
```

### Placeholders in a schema

Placeholders are not replaced in schema DDL, where MySQL rejects them.

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE t (a INT DEFAULT %s);
```

```sql
SELECT * FROM t
-- expanded: None
```

## Type spellings

Each dialect's spelling of a type reads as the one canonical name.

### Spellings in generic

```toml
[tool.sqlty]
dialect = "generic"
```

```sql
SELECT CAST(x AS REAL) AS c FROM t
-- columns: c: float (FLOAT)

SELECT CAST(x AS BLOB) AS c FROM t
-- columns: c: bytes (VARBINARY)

SELECT CAST(x AS TIME WITH TIME ZONE) AS c FROM t
-- columns: c: datetime.time (TIMETZ)

SELECT CAST(x AS TIME WITHOUT TIME ZONE) AS c FROM t
-- columns: c: datetime.time (TIME)

SELECT CAST(x AS INT1) AS c FROM t
-- columns: c: int (TINYINT)

SELECT CAST(x AS INT2) AS c FROM t
-- columns: c: int (SMALLINT)

SELECT CAST(x AS INT16) AS c FROM t
-- columns: c: int (SMALLINT)

SELECT CAST(x AS INT32) AS c FROM t
-- columns: c: int (INT)

SELECT CAST(x AS INT8) AS c FROM t
-- columns: c: int (BIGINT)

SELECT CAST(x AS INT64) AS c FROM t
-- columns: c: int (BIGINT)

SELECT CAST(x AS UINT64) AS c FROM t
-- columns: c: int (UBIGINT)

SELECT CAST(x AS HUGEINT) AS c FROM t
-- columns: c: int (INT128)

SELECT CAST(x AS FLOAT32) AS c FROM t
-- columns: c: float (FLOAT)

SELECT CAST(x AS FLOAT64) AS c FROM t
-- columns: c: float (DOUBLE)

SELECT CAST(x AS NUMBER) AS c FROM t
-- columns: c: decimal.Decimal (DECIMAL)

SELECT CAST(x AS BIGNUMERIC) AS c FROM t
-- columns: c: decimal.Decimal (BIGDECIMAL)

SELECT CAST(x AS VARCHAR2) AS c FROM t
-- columns: c: str (VARCHAR)

SELECT CAST(x AS NVARCHAR2) AS c FROM t
-- columns: c: str (VARCHAR)

SELECT CAST(x AS CLOB) AS c FROM t
-- columns: c: str (TEXT)

SELECT CAST(x AS UNIQUEIDENTIFIER) AS c FROM t
-- columns: c: uuid.UUID (UUID)

SELECT CAST(x AS DATETIME2) AS c FROM t
-- columns: c: datetime.datetime (TIMESTAMP)

SELECT CAST(x AS TIMESTAMP_TZ) AS c FROM t
-- columns: c: datetime.datetime (TIMESTAMPTZ)

SELECT CAST(x AS TIMESTAMP_LTZ) AS c FROM t
-- columns: c: datetime.datetime (TIMESTAMPTZ)

SELECT CAST(x AS DATETIMEOFFSET) AS c FROM t
-- columns: c: datetime.datetime (TIMESTAMPTZ)

SELECT CAST(x AS FLOAT8) AS c FROM t
-- columns: c: float (DOUBLE)

SELECT CAST(x AS FLOAT4) AS c FROM t
-- columns: c: float (FLOAT)

SELECT CAST(x AS DEC) AS c FROM t
-- columns: c: decimal.Decimal (DECIMAL)

SELECT CAST(x AS FIXED) AS c FROM t
-- columns: c: decimal.Decimal (DECIMAL)

SELECT CAST(x AS CHARACTER VARYING) AS c FROM t
-- columns: c: str (VARCHAR)

SELECT CAST(x AS NVARCHAR) AS c FROM t
-- columns: c: str (VARCHAR)

SELECT CAST(x AS CHARACTER LARGE OBJECT) AS c FROM t
-- columns: c: str (TEXT)

SELECT CAST(x AS CHAR LARGE OBJECT) AS c FROM t
-- columns: c: str (TEXT)

SELECT CAST(x AS CHARACTER) AS c FROM t
-- columns: c: str (CHAR)

SELECT CAST(x AS NCHAR) AS c FROM t
-- columns: c: str (CHAR)

SELECT CAST(x AS TINYTEXT) AS c FROM t
-- columns: c: str (TEXT)

SELECT CAST(x AS TINYBLOB) AS c FROM t
-- columns: c: bytes (BLOB)

SELECT CAST(x AS STRING) AS c FROM t
-- columns: c: str (TEXT)

SELECT CAST(x AS BYTEA) AS c FROM t
-- columns: c: bytes (VARBINARY)

SELECT CAST(x AS BINARY LARGE OBJECT) AS c FROM t
-- columns: c: bytes (VARBINARY)
```

### Spellings in mysql

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT CAST(x AS INTEGER(10)) AS c FROM t
-- columns: c: int (INT(10))

SELECT CAST(x AS REAL) AS c FROM t
-- columns: c: float (DOUBLE)

SELECT CAST(x AS BLOB) AS c FROM t
-- columns: c: bytes (BLOB)

SELECT CAST(x AS DATETIME2) AS c FROM t
-- columns: c: datetime.datetime (TIMESTAMPTZ)
```

### Spellings in bigquery

```toml
[tool.sqlty]
dialect = "bigquery"
```

```sql
SELECT CAST(x AS BYTES) AS c FROM t
-- columns: c: bytes (BINARY)
```

### Spellings in postgres

```toml
[tool.sqlty]
dialect = "postgres"
```

```sql
SELECT CAST(x AS BIT VARYING(3)) AS c FROM t
-- columns: c: str (VARBIT(3))
```

### Spellings in clickhouse

```toml
[tool.sqlty]
dialect = "clickhouse"
```

```sql
SELECT CAST(x AS INT8) AS c FROM t
-- columns: c: int (TINYINT)
```

## Values kept

A cast to a number, date, time or duration gives a Python type that keeps the value; SQLite stores decimals as floats and dates as text.

### Values kept in postgres

```toml
[tool.sqlty]
dialect = "postgres"
```

```sql
SELECT CAST(x AS BIGINT) AS c FROM t
-- columns: c: int (BIGINT)

SELECT CAST(x AS DECIMAL(10, 2)) AS c FROM t
-- columns: c: decimal.Decimal (DECIMAL(10, 2))

SELECT CAST(x AS DATE) AS c FROM t
-- columns: c: datetime.date (DATE)

SELECT CAST(x AS TIMESTAMPTZ) AS c FROM t
-- columns: c: datetime.datetime (TIMESTAMPTZ)

SELECT CAST(x AS INTERVAL) AS c FROM t
-- columns: c: datetime.timedelta (INTERVAL)
```

### Values kept in mysql

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT CAST(x AS SIGNED) AS c FROM t
-- columns: c: int (BIGINT)

SELECT CAST(x AS DECIMAL(10, 2)) AS c FROM t
-- columns: c: decimal.Decimal (DECIMAL(10, 2))

SELECT CAST(x AS DATE) AS c FROM t
-- columns: c: datetime.date (DATE)

SELECT CAST(x AS TIME) AS c FROM t
-- columns: c: datetime.timedelta (TIME)
```

### Values kept in sqlite

```toml
[tool.sqlty]
dialect = "sqlite"
```

```sql
SELECT CAST(x AS INTEGER) AS c FROM t
-- columns: c: int (INT)

SELECT CAST(x AS DECIMAL(10, 2)) AS c FROM t
-- columns: c: float (DECIMAL(10, 2))

SELECT CAST(x AS DATE) AS c FROM t
-- columns: c: str (DATE)

SELECT CAST(x AS TIMESTAMP) AS c FROM t
-- columns: c: str (TIMESTAMP)
```

### Values kept in duckdb

```toml
[tool.sqlty]
dialect = "duckdb"
```

```sql
SELECT CAST(x AS HUGEINT) AS c FROM t
-- columns: c: int (INT128)

SELECT CAST(x AS DECIMAL(10, 2)) AS c FROM t
-- columns: c: decimal.Decimal (DECIMAL(10, 2))

SELECT CAST(x AS DATE) AS c FROM t
-- columns: c: datetime.date (DATE)

SELECT CAST(x AS TIMESTAMP) AS c FROM t
-- columns: c: datetime.datetime (TIMESTAMP)

SELECT CAST(x AS INTERVAL) AS c FROM t
-- columns: c: datetime.timedelta (INTERVAL)
```
