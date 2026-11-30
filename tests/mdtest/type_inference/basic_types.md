# Type Inference: Basic Types

A cast gives a column its Python type. Without casts the row type is unknown.

## Casts decide the row type

```sql
SELECT id::INTEGER FROM users
-- inferred: tuple[int]

-- All integer-like SQL types map to Python `int`:
SELECT a::INTEGER, b::BIGINT, c::SMALLINT, d::TINYINT FROM t
-- inferred: tuple[int, int, int, int]

SELECT name::TEXT, email::VARCHAR, code::CHAR FROM users
-- inferred: tuple[str, str, str]

SELECT price::FLOAT, score::DOUBLE, rating::DECIMAL FROM products
-- inferred: tuple[float, float, decimal.Decimal]

SELECT
    id::INTEGER,
    name::TEXT,
    price::FLOAT,
    active::BOOLEAN,
    COUNT(*)::INTEGER
FROM products
-- inferred: tuple[int, str, float, bool, int]

-- No explicit casts leaves the row type unknown
SELECT id, name FROM users
-- inferred: None

-- Single column returns single-element tuple
SELECT COUNT(*) FROM users
-- inferred: tuple[int]

-- Invalid SQL and plain INSERT return None
INVALID SQL QUERY
-- inferred: None

INSERT INTO users VALUES (1, 'test')
-- inferred: None

-- RETURNING clause
UPDATE users SET name = 'test' RETURNING id::INTEGER, name::TEXT
-- inferred: tuple[int, str]

SELECT
    birth_date::DATE,
    created_at::TIMESTAMP,
    updated_at::TIMESTAMPTZ,
    event_time::DATETIME,
    scheduled::TIME,
    notify_at::TIMETZ,
    duration::INTERVAL
FROM events
-- inferred: tuple[datetime.date, datetime.datetime, datetime.datetime, datetime.datetime, datetime.time, datetime.time, datetime.timedelta]

SELECT user_id::UUID, name::TEXT FROM users
-- inferred: tuple[uuid.UUID, str]

SELECT tags::INT[], metadata::JSON, extra::JSONB FROM t
-- inferred: tuple[list[int], typing.Any, typing.Any]
```

## PostgreSQL dialect with named parameters

```toml
[tool.sqlty]
dialect = "postgres"
```

```sql
SELECT id::INTEGER FROM users WHERE id = :id
-- inferred: tuple[int]
```

## MySQL dialect with CAST

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT CAST(id AS SIGNED) FROM users
-- inferred: tuple[int]
```
