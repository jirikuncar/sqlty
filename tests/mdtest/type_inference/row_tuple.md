# Row Tuples

Rows are typed as `tuple[T, ...]`, one element per column.

## Columns

```sql
SELECT id::INTEGER, name::TEXT FROM users
-- inferred: tuple[int, str]
```

```sql
SELECT
    id::INTEGER,
    name::TEXT,
    price::FLOAT,
    active::BOOLEAN,
    created_at::TIMESTAMP
FROM products
-- inferred: tuple[int, str, float, bool, datetime.datetime]
```
