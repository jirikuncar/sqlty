# PostgreSQL Aggregate Functions

Aggregates have their own result types, and a cast picks the Python type when sqlty cannot.

```toml
[tool.sqlty]
dialect = "postgres"
```

## Single aggregates

```sql
SELECT COUNT(*) FROM users
-- inferred: tuple[int]

-- COUNT DISTINCT returns int
SELECT COUNT(DISTINCT email)::INTEGER FROM users
-- inferred: tuple[int]

-- SUM without cast or schema defaults to Decimal
SELECT SUM(amount) FROM orders
-- inferred: tuple[decimal.Decimal | None]

-- AVG of an unknown column is Decimal
SELECT AVG(score) FROM tests
-- inferred: None

-- SUM with explicit cast
SELECT SUM(quantity)::INTEGER FROM order_items
-- inferred: tuple[int | None]
```

## Several aggregates in one query

```sql
SELECT
    COUNT(*)::INTEGER,
    SUM(total)::FLOAT,
    AVG(total)::FLOAT,
    MIN(created_at)::TIMESTAMP,
    MAX(created_at)::TIMESTAMP
FROM orders
-- inferred: tuple[int, float | None, float | None, datetime.datetime | None, datetime.datetime | None]

-- GROUP BY with multiple aggregates
SELECT
    department::TEXT,
    COUNT(*)::INTEGER,
    AVG(salary)::FLOAT,
    MIN(hire_date)::DATE,
    MAX(salary)::FLOAT
FROM employees
GROUP BY department
HAVING COUNT(*) > 5
-- inferred: tuple[str, int, float, datetime.date, float]

-- Aggregates over CASE and STRING_AGG
SELECT
    category::TEXT,
    SUM(CASE WHEN active THEN 1 ELSE 0 END)::INTEGER
FROM products
GROUP BY category
-- inferred: tuple[str, int]

SELECT
    user_id::INTEGER,
    STRING_AGG(tag, ', ')::TEXT
FROM user_tags
GROUP BY user_id
-- inferred: tuple[int, str]
```

## MIN and MAX of varchar are text

PostgreSQL has no `min` or `max` for `varchar`; it reads the column as `text`.
`char(n)` has its own.

`schema.sql`:

```sql
CREATE TABLE codes (v VARCHAR(20) NOT NULL, c CHAR(3) NOT NULL);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

```sql
SELECT max(v), min(v), max(c) FROM codes
-- columns: max: str | None (TEXT)
-- columns: min: str | None (TEXT)
-- columns: max: str | None (CHAR(3))
```
