# Function Result Types

Functions give a type from their name and arguments. Unknown functions give none.

## Aggregates, string and time functions

```sql
SELECT SUM(amount) FROM orders
-- inferred: tuple[decimal.Decimal | None]

-- AVG without a cast has no type
SELECT AVG(score) FROM tests
-- inferred: None

SELECT TRIM(' ' FROM name) FROM users
-- inferred: tuple[str]

SELECT CONCAT(first_name, ' ', last_name) FROM users
-- inferred: tuple[str]

SELECT MY_CUSTOM_FUNCTION(data) FROM table_name
-- inferred: None

-- EXTRACT is Decimal in PostgreSQL
SELECT EXTRACT(YEAR FROM created_at) FROM events
-- inferred: tuple[decimal.Decimal]

SELECT NOW()
-- inferred: tuple[datetime.datetime]

SELECT CURRENT_TIMESTAMP
-- inferred: tuple[datetime.datetime]
```

## SQL that results in empty column list

PostgreSQL returns one row without columns.

```sql
SELECT
-- inferred: tuple[()]
```

### MySQL rejects it

```toml
[tool.sqlty]
dialect = "mysql"
```

```sql
SELECT
-- inferred: None
```
