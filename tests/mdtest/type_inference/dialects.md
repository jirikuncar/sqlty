# Dialect-specific Type Inference

## Other dialects

Any dialect [sqlparser-rs](https://github.com/apache/datafusion-sqlparser-rs)
knows is parsed with its own rules (`tsql` is `mssql`); unknown names read as
generic SQL. Common type names are spelled the PostgreSQL way.

### BigQuery

```toml
[tool.sqlty]
dialect = "bigquery"
schema = "schema.sql"
```

`schema.sql`:
```sql
CREATE TABLE t (a INT64, b FLOAT64, c BIGNUMERIC, d STRING, e BYTES, f BOOL)
```

```sql
SELECT * FROM t
-- inferred: tuple[int | None, float | None, decimal.Decimal | None, str | None, bytes | None, bool | None]
-- columns: a: int | None (BIGINT)
-- columns: b: float | None (DOUBLE)
-- columns: c: decimal.Decimal | None (BIGDECIMAL)
-- columns: d: str | None (TEXT)
-- columns: e: bytes | None (BINARY)
-- columns: f: bool | None (BOOLEAN)
```

### Snowflake

```toml
[tool.sqlty]
dialect = "snowflake"
schema = "schema.sql"
```

`schema.sql`:
```sql
CREATE TABLE t (a NUMBER(10,2), b TIMESTAMP_NTZ, c TIMESTAMP_TZ, d TIMESTAMP_LTZ, e VARCHAR)
```

```sql
SELECT * FROM t
-- inferred: tuple[decimal.Decimal | None, datetime.datetime | None, datetime.datetime | None, datetime.datetime | None, str | None]
-- columns: a: decimal.Decimal | None (DECIMAL(10, 2))
-- columns: b: datetime.datetime | None (TIMESTAMP)
-- columns: c: datetime.datetime | None (TIMESTAMPTZ)
-- columns: d: datetime.datetime | None (TIMESTAMPTZ)
-- columns: e: str | None (VARCHAR)
```

### ClickHouse

```toml
[tool.sqlty]
dialect = "clickhouse"
schema = "schema.sql"
```

`schema.sql`:
```sql
CREATE TABLE t (a Int8, b Int32, c UInt64, d Float32, e Float64, f String)
```

```sql
SELECT * FROM t
-- inferred: tuple[int | None, int | None, int | None, float | None, float | None, str | None]
-- columns: a: int | None (TINYINT)
-- columns: b: int | None (INT)
-- columns: c: int | None (UBIGINT)
-- columns: d: float | None (FLOAT)
-- columns: e: float | None (DOUBLE)
-- columns: f: str | None (TEXT)

SELECT coalesce(a, b, 0) AS n FROM t
-- columns: n: int (INT)
```

### T-SQL

```toml
[tool.sqlty]
dialect = "tsql"
schema = "schema.sql"
```

`schema.sql`:
```sql
CREATE TABLE t (a INT, b DATETIME2, c DATETIMEOFFSET, d UNIQUEIDENTIFIER, e NVARCHAR(10))
```

```sql
SELECT * FROM t
-- inferred: tuple[int | None, datetime.datetime | None, datetime.datetime | None, uuid.UUID | None, str | None]
-- columns: a: int | None (INT)
-- columns: b: datetime.datetime | None (TIMESTAMP)
-- columns: c: datetime.datetime | None (TIMESTAMPTZ)
-- columns: d: uuid.UUID | None (UUID)
-- columns: e: str | None (VARCHAR(10))
```

### Oracle

```toml
[tool.sqlty]
dialect = "oracle"
schema = "schema.sql"
```

`schema.sql`:
```sql
CREATE TABLE t (a NUMBER(10,2), b VARCHAR2(20), c CLOB, d DATE)
```

```sql
SELECT * FROM t
-- inferred: tuple[float | None, str | None, str | None, datetime.date | None]
-- columns: a: float | None (DECIMAL(10, 2))
-- columns: b: str | None (VARCHAR(20))
-- columns: c: str | None (TEXT)
-- columns: d: datetime.date | None (DATE)
```

### Generic SQL

```toml
[tool.sqlty]
dialect = "generic"
```

```sql
SELECT CAST(id AS INTEGER) FROM t
-- inferred: tuple[int]
```

## Integer literals past 32 bits in DuckDB

```toml
[tool.sqlty]
dialect = "duckdb"
```

```sql
SELECT 2147483647 AS a, 2147483648 AS b, 9223372036854775808 AS c
-- columns: a: int (INT)
-- columns: b: int (BIGINT)
-- columns: c: int (INT128)
```

## Integer literals beside other integer types in DuckDB

A literal takes the type of an integer it meets. Two integers of different types take the
smallest type that holds both.

```toml
[tool.sqlty]
dialect = "duckdb"
schema = "schema.sql"
```

`schema.sql`:
```sql
CREATE TABLE t (
    s SMALLINT NOT NULL, i INTEGER NOT NULL, b BIGINT NOT NULL, h HUGEINT NOT NULL,
    ut UTINYINT NOT NULL, ub UBIGINT NOT NULL, d DOUBLE NOT NULL,
    ck INTEGER NOT NULL CHECK (ck IN (1, 2))
)
```

```sql
SELECT coalesce(s, 1) AS a, coalesce(1, s) AS b, coalesce(i, 3000000000) AS c, coalesce(ub, 1) AS d, coalesce(h, 0) AS e FROM t
-- columns: a: int (SMALLINT)
-- columns: b: int (SMALLINT)
-- columns: c: int (BIGINT)
-- columns: d: int (UBIGINT)
-- columns: e: int (INT128)

SELECT coalesce(b, ut) AS a, coalesce(i, ub) AS b, coalesce(ut, ub) AS c, coalesce(s, ck) AS d FROM t
-- columns: a: int (BIGINT)
-- columns: b: int (INT128)
-- columns: c: int (UBIGINT)
-- columns: d: int (INT)

SELECT b AS a FROM t UNION ALL SELECT ut FROM t
-- columns: a: int (BIGINT)

SELECT d AS a, 9223372036854775808 AS b FROM t UNION ALL SELECT 9223372036854775808, d FROM t
-- columns: a: float (DOUBLE)
-- columns: b: float (DOUBLE)

SELECT CASE WHEN i > 0 THEN 1 ELSE 2 END AS a, i + -2147483648 AS b, coalesce(9223372036854775808, d) AS c FROM t
-- columns: a: typing.Literal[1, 2] (INT)
-- columns: b: int (INT)
-- columns: c: float (DOUBLE)

SELECT 340282366920938463463374607431768211455 AS a, 340282366920938463463374607431768211456 AS b, - -1 AS c
-- columns: a: int (UINT128)
-- columns: b: int (None)
-- columns: c: int (INT)

SELECT -2147483648 AS a, -9223372036854775808 AS b, 1.5 AS c, 1e3 AS d, true AS e
-- columns: a: int (BIGINT)
-- columns: b: int (BIGINT)
-- columns: c: decimal.Decimal (DECIMAL)
-- columns: d: float (DOUBLE)
-- columns: e: bool (BOOLEAN)
```

## Integer literals beside other integer types in SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:
```sql
CREATE TABLE t (ub UBIGINT NOT NULL, o BOOLEAN NOT NULL)
```

```sql
SELECT ub AS a, 1 AS b FROM t UNION ALL SELECT 1, o FROM t
-- columns: a: int (UBIGINT)
-- columns: b: int (BOOLEAN)
```

## Integer literals past 64 bits in SQLite

SQLite reads an integer literal that does not fit 64 bits as `REAL`.

```toml
[tool.sqlty]
dialect = "sqlite"
```

```sql
SELECT 9223372036854775807 AS a, 9223372036854775808 AS b
-- columns: a: int (BIGINT)
-- columns: b: float (DOUBLE)
```
