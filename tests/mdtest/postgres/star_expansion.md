# Star Expansion

`*` and `t.*` expand to the columns of the tables in the schema, each with its type; a star that cannot be resolved is left alone.

## Single table

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    email VARCHAR(255)
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

```sql
SELECT * FROM users
-- expanded: SELECT id::INT, name::TEXT, email::VARCHAR(255) FROM users
```

## No schema

Without a schema there is nothing to expand.

```sql
SELECT * FROM users
-- expanded: None
```

## Stars over a schema

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL
);

CREATE TABLE orders (
    order_id INTEGER PRIMARY KEY,
    user_id INTEGER NOT NULL,
    amount NUMERIC NOT NULL
);
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

### Qualified star

```sql
SELECT users.* FROM users
-- expanded: SELECT users.id::INT, users.name::TEXT FROM users
```

With a table alias:

```sql
SELECT u.* FROM users u
-- expanded: SELECT u.id::INT, u.name::TEXT FROM users u
```

### Other projections are kept verbatim

```sql
SELECT *, id::INTEGER + 1 AS next_id FROM users
-- expanded: SELECT id::INT, name::TEXT, id::INTEGER + 1 AS next_id FROM users
```

### No star or an unknown table returns None

```sql
SELECT id::INTEGER, name::TEXT FROM users
-- expanded: None
```

```sql
SELECT * FROM unknown_table
-- expanded: None
```

### Multi-table stars keep their qualifiers

A bare `*` over several tables lists each table's columns qualified by its alias
(or name), in `FROM` order, so no column is ambiguous; a `t.*` keeps its
qualifier. The expanded query has the same row type.

```sql
SELECT * FROM users, orders
-- expanded: SELECT users.id::INT, users.name::TEXT, orders.order_id::INT, orders.user_id::INT, orders.amount::DECIMAL FROM users, orders
-- inferred: tuple[int, str, int, int, decimal.Decimal]
```

```sql
SELECT * FROM users u JOIN orders o ON o.user_id = u.id
-- expanded: SELECT u.id::INT, u.name::TEXT, o.order_id::INT, o.user_id::INT, o.amount::DECIMAL FROM users u JOIN orders o ON o.user_id = u.id
-- inferred: tuple[int, str, int, int, decimal.Decimal]
```

```sql
SELECT * FROM users u LEFT JOIN orders o ON o.user_id = u.id
-- expanded: SELECT u.id::INT, u.name::TEXT, o.order_id::INT, o.user_id::INT, o.amount::DECIMAL FROM users u LEFT JOIN orders o ON o.user_id = u.id
-- inferred: tuple[int, str, int | None, int | None, decimal.Decimal | None]
```

```sql
SELECT u.*, o.amount FROM users u JOIN orders o ON o.user_id = u.id
-- expanded: SELECT u.id::INT, u.name::TEXT, o.amount FROM users u JOIN orders o ON o.user_id = u.id
```

#### What stays a star

`USING` and `NATURAL` joins merge the joined columns, a subquery's columns are
not in the schema, and a quoted alias would need quoting: those are left alone.

```sql
SELECT * FROM users JOIN orders USING (id)
-- expanded: None
```

```sql
SELECT * FROM users u JOIN (SELECT 1 AS n) s ON true
-- expanded: None
```

```sql
SELECT * FROM users "U" JOIN orders o ON true
-- expanded: None
```

## Column types in the expansion

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT, score NUMERIC(10,2));CREATE TABLE orders (oid INT4, user_id INT, placed TIMESTAMP WITH TIME ZONE);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

A numeric keeps its precision.

```sql
SELECT * FROM users
-- expanded: SELECT id::INT, name::TEXT, score::DECIMAL(10, 2) FROM users
```

```sql
SELECT o.*, 1 AS one FROM orders o
-- expanded: SELECT o.oid::INT, o.user_id::INT, o.placed::TIMESTAMPTZ, 1 AS one FROM orders o
```

A table the schema lacks, next to one it has, leaves the star alone.

```sql
SELECT * FROM users, audit_log
-- expanded: None
```

## Quoted column names keep their quotes

`schema.sql`:
```sql
CREATE TABLE t (id INTEGER, "My Col" TEXT);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

```sql
SELECT * FROM t
-- expanded: SELECT id::INT, "My Col"::TEXT FROM t
-- columns: id: int | None (INT)
-- columns: My Col: str | None (TEXT)
```

```python
q = SQL[tuple[int, str]]('--sql\nSELECT * FROM t')
# fixed: q = SQL[tuple[int | None, str | None]]('--sql\nSELECT id::INT, "My Col"::TEXT FROM t')
```
