# Function Result Types

## SUM without a cast

```sql
SELECT SUM(amount) FROM orders
-- inferred: tuple[decimal.Decimal | None]
```

## AVG without a cast has no type

```sql
SELECT AVG(score) FROM tests
-- inferred: None
```

## TRIM function is recognized

```sql
SELECT TRIM(' ' FROM name) FROM users
-- inferred: tuple[str]
```

## CONCAT function

```sql
SELECT CONCAT(first_name, ' ', last_name) FROM users
-- inferred: tuple[str]
```

## Unknown functions return None

```sql
SELECT MY_CUSTOM_FUNCTION(data) FROM table_name
-- inferred: None
```

```sql
SELECT WEIRD_FUNC(x, y) FROM z
-- inferred: None
```

## EXTRACT is Decimal in PostgreSQL

```sql
SELECT EXTRACT(YEAR FROM created_at) FROM events
-- inferred: tuple[decimal.Decimal]
```

## Current time

```sql
SELECT NOW()
-- inferred: tuple[datetime.datetime]
```

```sql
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
