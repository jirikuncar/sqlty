# SQLite CHECK values

SQLite enforces `CHECK`, so a text or integer column limited by `CHECK (col IN (...))`
is a `typing.Literal` of the listed values.

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE orders (
    id INTEGER PRIMARY KEY,
    status TEXT NOT NULL CHECK (status IN ('pending', 'paid')),
    priority INTEGER CHECK (priority = 1 OR priority = 2),
    note TEXT,
    CHECK (note IN ('a', 'b') OR note IS NULL)
);
CREATE VIEW paid AS SELECT id, status FROM orders;
CREATE TABLE t (
    id INTEGER PRIMARY KEY,
    nocase TEXT COLLATE NOCASE CHECK (nocase IN ('a', 'b')),
    plain TEXT COLLATE BINARY CHECK (plain IN ('a', 'b')),
    dup TEXT CHECK (dup IN ('a', 'b', 'a'))
);
```

## Column and table CHECK

```sql
SELECT status, priority, note FROM orders
-- columns: status: typing.Literal['pending', 'paid'] (TEXT)
-- columns: priority: typing.Literal[1, 2] | None (INT)
-- columns: note: typing.Literal['a', 'b'] | None (TEXT)
```

Values carry through `CASE`, `UNION` and views.

```sql
SELECT status FROM paid UNION ALL SELECT CASE WHEN 1 THEN 'x' ELSE 'y' END
-- columns: status: typing.Literal['pending', 'paid', 'x', 'y'] (TEXT)
```

`rewrite` writes the `Literal`:

```python
q = "--sql\nSELECT status FROM orders"
# rewritten: q = SQL[tuple[typing.Literal['pending', 'paid']]]("--sql\nSELECT status FROM orders")
```

## COLLATE NOCASE does not bound the values

A column compared case-insensitively stores and returns `'A'` for `CHECK (s IN ('a', 'b'))`,
so only a binary collation keeps the values.

```sql
SELECT nocase, plain, dup FROM t
-- columns: nocase: str | None (TEXT)
-- columns: plain: typing.Literal['a', 'b'] | None (TEXT)
-- columns: dup: typing.Literal['a', 'b'] | None (TEXT)
```
