# DuckDB query parameters

```toml
[tool.sqlty]
dialect = "duckdb"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER NOT NULL, name VARCHAR NOT NULL, born TIMESTAMP);
```

## Function arguments

Overloads that differ in an argument give it text when one of them takes text, and no type
otherwise.

```sql
SELECT lower(?) AS a, left(?, ?) AS b, split_part(name, ?, ?) AS c FROM users
-- params: 1: str (TEXT)
-- params: 2: str (TEXT)
-- params: 3: int (BIGINT)
-- params: 4: str (TEXT)
-- params: 5: int (INT)

SELECT date_trunc(?, born) AS a, greatest(id, ?) AS b, bin(?) AS c FROM users
-- params: 1: str (TEXT)
-- params: 2: int (INT)
-- params: 3: None (None)
```
