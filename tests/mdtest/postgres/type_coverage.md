# PostgreSQL Type Coverage

All 27 SQL types map to Python types; one query casts to each of them, and the sections after it cover the spellings around them.

```toml
[tool.sqlty]
dialect = "postgres"
```

## All 27 types in one query

Every mapped type appears in this query, so each one has a Python type:

```sql
SELECT
    c01::INT, c02::INTEGER, c03::BIGINT, c04::SMALLINT, c05::TINYINT,
    c06::FLOAT, c07::DOUBLE, c08::REAL, c09::DECIMAL, c10::NUMERIC,
    c11::TEXT, c12::VARCHAR, c13::CHAR, c14::STRING,
    c15::BOOLEAN, c16::BOOL,
    c17::DATE, c18::TIMESTAMP, c19::TIMESTAMPTZ, c20::DATETIME,
    c21::TIME, c22::TIMETZ, c23::INTERVAL,
    c24::INT[], c25::JSON, c26::JSONB,
    c27::UUID
FROM t
-- inferred: tuple[int, int, int, int, int, float, float, float, decimal.Decimal, decimal.Decimal, str, str, str, str, bool, bool, datetime.date, datetime.datetime, datetime.datetime, datetime.datetime, datetime.time, datetime.time, datetime.timedelta, list[int], typing.Any, typing.Any, uuid.UUID]
```

## Parameterized string types

VARCHAR(N) and CHAR(N) strip the parameter:

```sql
SELECT name::VARCHAR(255), code::CHAR(10) FROM t
-- inferred: tuple[str, str]
```

## Binary types

```sql
SELECT
    id::INTEGER,
    document::BYTEA,
    image::BLOB
FROM files
-- inferred: tuple[int, bytes, bytes]
```

## Fixed-size array casts

PostgreSQL reads `x::INT[3]` as a cast (the size is ignored), not as a subscript.

```sql
SELECT a::INT[3], b::TEXT[2][2], c::INT ARRAY[3] FROM t
-- inferred: tuple[list[int], list[list[str]], list[int]]
```

## Bare ARRAY cast is invalid

PostgreSQL needs an element type: `INT[]` or `INT ARRAY`, never plain `ARRAY`.

```sql
SELECT tags::ARRAY FROM t
-- inferred: None
```

## MySQL-only types are invalid

This file uses the default PostgreSQL dialect. Outside MySQL, `SET(...)` and
`UNSIGNED INTEGER` are parse errors, so nothing is inferred.

```sql
SELECT CAST(flags AS SET('x', 'y')), CAST(n AS UNSIGNED INTEGER) FROM t
-- inferred: None
```

## Unknown type leaves the row type unknown

```sql
SELECT value::CUSTOM_TYPE FROM t
-- inferred: None
```
