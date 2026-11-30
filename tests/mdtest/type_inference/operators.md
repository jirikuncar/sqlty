# Operator and predicate result types

Predicates are `bool`, `||` is text, and arithmetic promotes its numeric operands.

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email VARCHAR(255),
    created_at TIMESTAMP DEFAULT NOW(),
    big BIGINT,
    ratio DOUBLE PRECISION
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Operators give bool, text, numbers and dates

```sql
-- Predicates are bool, concatenation is text
SELECT
    email IS NULL AS no_email,
    id = 1 AS is_first,
    NOT (id > 1) AS small,
    name || '!' AS shout
FROM users
-- inferred: tuple[bool, bool, bool, str]

SELECT
    id IN (1, 2) AS a,
    id BETWEEN 1 AND 5 AS b,
    name LIKE 'a%' AS c,
    name ILIKE 'a%' AS d,
    email IS DISTINCT FROM name AS e,
    id > 1 AND id < 5 AS f,
    EXISTS (SELECT 1 FROM users) AS g
FROM users
-- columns: a: bool (BOOLEAN)
-- columns: b: bool (BOOLEAN)
-- columns: c: bool (BOOLEAN)
-- columns: d: bool (BOOLEAN)
-- columns: e: bool (BOOLEAN)
-- columns: f: bool (BOOLEAN)
-- columns: g: bool (BOOLEAN)

-- JSON operators
SELECT
    '{}'::jsonb ->> 'a' AS a,
    '{}'::jsonb -> 'a' AS b,
    '{}'::jsonb #>> '{a}' AS c,
    '{}'::jsonb #> '{a}' AS d,
    '{}'::jsonb @> '{}' AS e,
    '{}'::jsonb ? 'a' AS f
-- columns: a: str | None (TEXT)
-- columns: b: typing.Any (JSONB)
-- columns: c: str | None (TEXT)
-- columns: d: typing.Any (JSONB)
-- columns: e: bool (BOOLEAN)
-- columns: f: bool (BOOLEAN)

-- Arithmetic promotes numeric operands
SELECT id + 1 AS a, id + big AS b, id * ratio AS c, big - id AS d, id + %(n)s AS e FROM users
-- columns: a: int (INT)
-- columns: b: int | None (BIGINT)
-- columns: c: float | None (DOUBLE)
-- columns: d: int | None (BIGINT)
-- columns: e: int | None (INT)

-- A decimal literal is `NUMERIC`.
SELECT id * 2.5 AS a, ratio + 0.5 AS b FROM users
-- columns: a: decimal.Decimal (DECIMAL)
-- columns: b: float | None (DOUBLE)

-- Date arithmetic
SELECT created_at + INTERVAL '1 day' AS a, created_at - created_at AS b FROM users
-- columns: a: datetime.datetime | None (TIMESTAMP)
-- columns: b: datetime.timedelta | None (INTERVAL)
```
