# Scalar types per dialect

The Python type of each common integer, decimal, date and interval type name, per dialect.
They differ where the driver does: SQLite stores dates as text and MySQL's `TIME` is a duration.

## PostgreSQL

```toml
[tool.sqlty]
dialect = "postgres"
```

```sql
SELECT CAST(NULL AS SMALLINT) AS smallint, CAST(NULL AS INT) AS int, CAST(NULL AS BIGINT) AS bigint, CAST(NULL AS TINYINT) AS tinyint, CAST(NULL AS MEDIUMINT) AS mediumint, CAST(NULL AS SERIAL) AS serial, CAST(NULL AS BIGSERIAL) AS bigserial, CAST(NULL AS UBIGINT) AS ubigint, CAST(NULL AS INT128) AS int128, CAST(NULL AS UINT256) AS uint256, CAST(NULL AS DECIMAL) AS decimal, CAST(NULL AS UDECIMAL) AS udecimal, CAST(NULL AS BIGDECIMAL) AS bigdecimal, CAST(NULL AS DECFLOAT) AS decfloat, CAST(NULL AS DATE) AS date, CAST(NULL AS TIME) AS time, CAST(NULL AS TIMESTAMP) AS timestamp, CAST(NULL AS TIMESTAMPTZ) AS timestamptz, CAST(NULL AS DATETIME) AS datetime, CAST(NULL AS INTERVAL) AS interval
-- columns: smallint: int | None (SMALLINT)
-- columns: int: int | None (INT)
-- columns: bigint: int | None (BIGINT)
-- columns: tinyint: int | None (TINYINT)
-- columns: mediumint: int | None (MEDIUMINT)
-- columns: serial: int | None (SERIAL)
-- columns: bigserial: int | None (BIGSERIAL)
-- columns: ubigint: int | None (UBIGINT)
-- columns: int128: int | None (INT128)
-- columns: uint256: int | None (UINT256)
-- columns: decimal: decimal.Decimal | None (DECIMAL)
-- columns: udecimal: decimal.Decimal | None (UDECIMAL)
-- columns: bigdecimal: decimal.Decimal | None (BIGDECIMAL)
-- columns: decfloat: decimal.Decimal | None (DECFLOAT)
-- columns: date: datetime.date | None (DATE)
-- columns: time: datetime.time | None (TIME)
-- columns: timestamp: datetime.datetime | None (TIMESTAMP)
-- columns: timestamptz: datetime.datetime | None (TIMESTAMPTZ)
-- columns: datetime: datetime.datetime | None (DATETIME)
-- columns: interval: datetime.timedelta | None (INTERVAL)
```

## MySQL

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT CAST(NULL AS SMALLINT) AS smallint, CAST(NULL AS INT) AS int, CAST(NULL AS BIGINT) AS bigint, CAST(NULL AS TINYINT) AS tinyint, CAST(NULL AS MEDIUMINT) AS mediumint, CAST(NULL AS SERIAL) AS serial, CAST(NULL AS BIGSERIAL) AS bigserial, CAST(NULL AS UBIGINT) AS ubigint, CAST(NULL AS INT128) AS int128, CAST(NULL AS UINT256) AS uint256, CAST(NULL AS DECIMAL) AS decimal, CAST(NULL AS UDECIMAL) AS udecimal, CAST(NULL AS BIGDECIMAL) AS bigdecimal, CAST(NULL AS DECFLOAT) AS decfloat, CAST(NULL AS DATE) AS date, CAST(NULL AS TIME) AS time, CAST(NULL AS TIMESTAMP) AS timestamp, CAST(NULL AS TIMESTAMPTZ) AS timestamptz, CAST(NULL AS DATETIME) AS datetime, CAST(NULL AS INTERVAL) AS interval
-- columns: smallint: int | None (SMALLINT)
-- columns: int: int | None (INT)
-- columns: bigint: int | None (BIGINT)
-- columns: tinyint: int | None (TINYINT)
-- columns: mediumint: int | None (MEDIUMINT)
-- columns: serial: int | None (SERIAL)
-- columns: bigserial: int | None (BIGSERIAL)
-- columns: ubigint: int | None (UBIGINT)
-- columns: int128: int | None (INT128)
-- columns: uint256: int | None (UINT256)
-- columns: decimal: decimal.Decimal | None (DECIMAL)
-- columns: udecimal: decimal.Decimal | None (UDECIMAL)
-- columns: bigdecimal: decimal.Decimal | None (BIGDECIMAL)
-- columns: decfloat: decimal.Decimal | None (DECFLOAT)
-- columns: date: datetime.date | None (DATE)
-- columns: time: datetime.timedelta | None (TIME)
-- columns: timestamp: datetime.datetime | None (TIMESTAMPTZ)
-- columns: timestamptz: datetime.datetime | None (TIMESTAMPTZ)
-- columns: datetime: datetime.datetime | None (DATETIME)
-- columns: interval: datetime.timedelta | None (INTERVAL)
```

## SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
```

```sql
SELECT CAST(NULL AS SMALLINT) AS smallint, CAST(NULL AS INT) AS int, CAST(NULL AS BIGINT) AS bigint, CAST(NULL AS TINYINT) AS tinyint, CAST(NULL AS MEDIUMINT) AS mediumint, CAST(NULL AS SERIAL) AS serial, CAST(NULL AS BIGSERIAL) AS bigserial, CAST(NULL AS UBIGINT) AS ubigint, CAST(NULL AS INT128) AS int128, CAST(NULL AS UINT256) AS uint256, CAST(NULL AS DECIMAL) AS decimal, CAST(NULL AS UDECIMAL) AS udecimal, CAST(NULL AS BIGDECIMAL) AS bigdecimal, CAST(NULL AS DECFLOAT) AS decfloat, CAST(NULL AS DATE) AS date, CAST(NULL AS TIME) AS time, CAST(NULL AS TIMESTAMP) AS timestamp, CAST(NULL AS TIMESTAMPTZ) AS timestamptz, CAST(NULL AS DATETIME) AS datetime, CAST(NULL AS INTERVAL) AS interval
-- columns: smallint: int | None (SMALLINT)
-- columns: int: int | None (INT)
-- columns: bigint: int | None (BIGINT)
-- columns: tinyint: int | None (TINYINT)
-- columns: mediumint: int | None (MEDIUMINT)
-- columns: serial: int | None (SERIAL)
-- columns: bigserial: int | None (BIGSERIAL)
-- columns: ubigint: int | None (UBIGINT)
-- columns: int128: int | None (INT128)
-- columns: uint256: int | None (UINT256)
-- columns: decimal: float | None (DECIMAL)
-- columns: udecimal: float | None (UDECIMAL)
-- columns: bigdecimal: float | None (BIGDECIMAL)
-- columns: decfloat: float | None (DECFLOAT)
-- columns: date: str | None (DATE)
-- columns: time: str | None (TIME)
-- columns: timestamp: str | None (TIMESTAMP)
-- columns: timestamptz: str | None (TIMESTAMPTZ)
-- columns: datetime: str | None (DATETIME)
-- columns: interval: datetime.timedelta | None (INTERVAL)
```

## ClickHouse

```toml
[tool.sqlty]
dialect = "clickhouse"
```

```sql
SELECT CAST(NULL AS SMALLINT) AS smallint, CAST(NULL AS INT) AS int, CAST(NULL AS BIGINT) AS bigint, CAST(NULL AS TINYINT) AS tinyint, CAST(NULL AS MEDIUMINT) AS mediumint, CAST(NULL AS SERIAL) AS serial, CAST(NULL AS BIGSERIAL) AS bigserial, CAST(NULL AS UBIGINT) AS ubigint, CAST(NULL AS INT128) AS int128, CAST(NULL AS UINT256) AS uint256, CAST(NULL AS DECIMAL) AS decimal, CAST(NULL AS UDECIMAL) AS udecimal, CAST(NULL AS BIGDECIMAL) AS bigdecimal, CAST(NULL AS DECFLOAT) AS decfloat, CAST(NULL AS DATE) AS date, CAST(NULL AS TIME) AS time, CAST(NULL AS TIMESTAMP) AS timestamp, CAST(NULL AS TIMESTAMPTZ) AS timestamptz, CAST(NULL AS DATETIME) AS datetime, CAST(NULL AS INTERVAL) AS interval
-- columns: smallint: int | None (SMALLINT)
-- columns: int: int | None (INT)
-- columns: bigint: int | None (BIGINT)
-- columns: tinyint: int | None (TINYINT)
-- columns: mediumint: int | None (MEDIUMINT)
-- columns: serial: int | None (SERIAL)
-- columns: bigserial: int | None (BIGSERIAL)
-- columns: ubigint: int | None (UBIGINT)
-- columns: int128: int | None (INT128)
-- columns: uint256: int | None (UINT256)
-- columns: decimal: decimal.Decimal | None (DECIMAL)
-- columns: udecimal: decimal.Decimal | None (UDECIMAL)
-- columns: bigdecimal: decimal.Decimal | None (BIGDECIMAL)
-- columns: decfloat: decimal.Decimal | None (DECFLOAT)
-- columns: date: datetime.date | None (DATE)
-- columns: time: datetime.time | None (TIME)
-- columns: timestamp: datetime.datetime | None (TIMESTAMP)
-- columns: timestamptz: datetime.datetime | None (TIMESTAMPTZ)
-- columns: datetime: datetime.datetime | None (DATETIME)
-- columns: interval: datetime.timedelta | None (INTERVAL)
```

## DuckDB

```toml
[tool.sqlty]
dialect = "duckdb"
```

```sql
SELECT CAST(NULL AS SMALLINT) AS smallint, CAST(NULL AS INT) AS int, CAST(NULL AS BIGINT) AS bigint, CAST(NULL AS TINYINT) AS tinyint, CAST(NULL AS MEDIUMINT) AS mediumint, CAST(NULL AS SERIAL) AS serial, CAST(NULL AS BIGSERIAL) AS bigserial, CAST(NULL AS UBIGINT) AS ubigint, CAST(NULL AS INT128) AS int128, CAST(NULL AS UINT256) AS uint256, CAST(NULL AS DECIMAL) AS decimal, CAST(NULL AS UDECIMAL) AS udecimal, CAST(NULL AS BIGDECIMAL) AS bigdecimal, CAST(NULL AS DECFLOAT) AS decfloat, CAST(NULL AS DATE) AS date, CAST(NULL AS TIME) AS time, CAST(NULL AS TIMESTAMP) AS timestamp, CAST(NULL AS TIMESTAMPTZ) AS timestamptz, CAST(NULL AS DATETIME) AS datetime, CAST(NULL AS INTERVAL) AS interval
-- columns: smallint: int | None (SMALLINT)
-- columns: int: int | None (INT)
-- columns: bigint: int | None (BIGINT)
-- columns: tinyint: int | None (TINYINT)
-- columns: mediumint: int | None (MEDIUMINT)
-- columns: serial: int | None (SERIAL)
-- columns: bigserial: int | None (BIGSERIAL)
-- columns: ubigint: int | None (UBIGINT)
-- columns: int128: int | None (INT128)
-- columns: uint256: int | None (UINT256)
-- columns: decimal: decimal.Decimal | None (DECIMAL)
-- columns: udecimal: decimal.Decimal | None (UDECIMAL)
-- columns: bigdecimal: decimal.Decimal | None (BIGDECIMAL)
-- columns: decfloat: decimal.Decimal | None (DECFLOAT)
-- columns: date: datetime.date | None (DATE)
-- columns: time: datetime.time | None (TIME)
-- columns: timestamp: datetime.datetime | None (TIMESTAMP)
-- columns: timestamptz: datetime.datetime | None (TIMESTAMPTZ)
-- columns: datetime: datetime.datetime | None (DATETIME)
-- columns: interval: datetime.timedelta | None (INTERVAL)
```

## Oracle

```toml
[tool.sqlty]
dialect = "oracle"
```

```sql
SELECT CAST(NULL AS SMALLINT) AS smallint, CAST(NULL AS INT) AS int, CAST(NULL AS BIGINT) AS bigint, CAST(NULL AS TINYINT) AS tinyint, CAST(NULL AS MEDIUMINT) AS mediumint, CAST(NULL AS SERIAL) AS serial, CAST(NULL AS BIGSERIAL) AS bigserial, CAST(NULL AS UBIGINT) AS ubigint, CAST(NULL AS INT128) AS int128, CAST(NULL AS UINT256) AS uint256, CAST(NULL AS DECIMAL) AS decimal, CAST(NULL AS UDECIMAL) AS udecimal, CAST(NULL AS BIGDECIMAL) AS bigdecimal, CAST(NULL AS DECFLOAT) AS decfloat, CAST(NULL AS DATE) AS date, CAST(NULL AS TIME) AS time, CAST(NULL AS TIMESTAMP) AS timestamp, CAST(NULL AS TIMESTAMPTZ) AS timestamptz, CAST(NULL AS DATETIME) AS datetime, CAST(NULL AS INTERVAL) AS interval
-- columns: smallint: int | None (SMALLINT)
-- columns: int: int | None (INT)
-- columns: bigint: int | None (BIGINT)
-- columns: tinyint: int | None (TINYINT)
-- columns: mediumint: int | None (MEDIUMINT)
-- columns: serial: int | None (SERIAL)
-- columns: bigserial: int | None (BIGSERIAL)
-- columns: ubigint: int | None (UBIGINT)
-- columns: int128: int | None (INT128)
-- columns: uint256: int | None (UINT256)
-- columns: decimal: float | None (DECIMAL)
-- columns: udecimal: float | None (UDECIMAL)
-- columns: bigdecimal: float | None (BIGDECIMAL)
-- columns: decfloat: float | None (DECFLOAT)
-- columns: date: datetime.date | None (DATE)
-- columns: time: datetime.time | None (TIME)
-- columns: timestamp: datetime.datetime | None (TIMESTAMP)
-- columns: timestamptz: datetime.datetime | None (TIMESTAMPTZ)
-- columns: datetime: datetime.datetime | None (DATETIME)
-- columns: interval: datetime.timedelta | None (INTERVAL)
```

## Generic SQL

```toml
[tool.sqlty]
dialect = "generic"
```

```sql
SELECT CAST(NULL AS SMALLINT) AS smallint, CAST(NULL AS INT) AS int, CAST(NULL AS BIGINT) AS bigint, CAST(NULL AS TINYINT) AS tinyint, CAST(NULL AS MEDIUMINT) AS mediumint, CAST(NULL AS SERIAL) AS serial, CAST(NULL AS BIGSERIAL) AS bigserial, CAST(NULL AS UBIGINT) AS ubigint, CAST(NULL AS INT128) AS int128, CAST(NULL AS UINT256) AS uint256, CAST(NULL AS DECIMAL) AS decimal, CAST(NULL AS UDECIMAL) AS udecimal, CAST(NULL AS BIGDECIMAL) AS bigdecimal, CAST(NULL AS DECFLOAT) AS decfloat, CAST(NULL AS DATE) AS date, CAST(NULL AS TIME) AS time, CAST(NULL AS TIMESTAMP) AS timestamp, CAST(NULL AS TIMESTAMPTZ) AS timestamptz, CAST(NULL AS DATETIME) AS datetime, CAST(NULL AS INTERVAL) AS interval
-- columns: smallint: int | None (SMALLINT)
-- columns: int: int | None (INT)
-- columns: bigint: int | None (BIGINT)
-- columns: tinyint: int | None (TINYINT)
-- columns: mediumint: int | None (MEDIUMINT)
-- columns: serial: int | None (SERIAL)
-- columns: bigserial: int | None (BIGSERIAL)
-- columns: ubigint: int | None (UBIGINT)
-- columns: int128: int | None (INT128)
-- columns: uint256: int | None (UINT256)
-- columns: decimal: decimal.Decimal | None (DECIMAL)
-- columns: udecimal: decimal.Decimal | None (UDECIMAL)
-- columns: bigdecimal: decimal.Decimal | None (BIGDECIMAL)
-- columns: decfloat: decimal.Decimal | None (DECFLOAT)
-- columns: date: datetime.date | None (DATE)
-- columns: time: datetime.time | None (TIME)
-- columns: timestamp: datetime.datetime | None (TIMESTAMP)
-- columns: timestamptz: datetime.datetime | None (TIMESTAMPTZ)
-- columns: datetime: datetime.datetime | None (DATETIME)
-- columns: interval: datetime.timedelta | None (INTERVAL)
```

## MySQL spatial types elsewhere

`bytes` is how PyMySQL reads MySQL's spatial types; PostgreSQL has no type of that name.

```toml
[tool.sqlty]
dialect = "postgres"
```

```sql
SELECT CAST(NULL AS GEOMETRYCOLLECTION) AS shapes
-- columns: shapes: None (GEOMETRYCOLLECTION)
```
