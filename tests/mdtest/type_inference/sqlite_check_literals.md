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
CREATE TABLE person (
    id INTEGER PRIMARY KEY,
    has_pets CHAR(1) NOT NULL CHECK (has_pets IN ('Y', 'N')),
    status TEXT CHECK (status = 'new' OR status = 'done'),
    level INTEGER,
    CHECK (level IN (1, 2))
);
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

-- Values carry through `CASE`, `UNION` and views.
SELECT status FROM paid UNION ALL SELECT CASE WHEN 1 THEN 'x' ELSE 'y' END
-- columns: status: typing.Literal['pending', 'paid', 'x', 'y'] (TEXT)
```

`rewrite` writes the `Literal`:

```python
q = "--sql\nSELECT status FROM orders"
# rewritten: q = SQL[tuple[typing.Literal['pending', 'paid']]]("--sql\nSELECT status FROM orders")
```

## CHAR(n) and a table CHECK on a nullable column

`CHAR(1) NOT NULL` keeps its values and stays non-null; an `OR` of equalities and a table-level
`CHECK (level IN (1, 2))` give the same values, and the nullable column stays nullable.

```sql
SELECT has_pets, status, level FROM person
-- columns: has_pets: typing.Literal['Y', 'N'] (CHAR(1))
-- columns: status: typing.Literal['new', 'done'] | None (TEXT)
-- columns: level: typing.Literal[1, 2] | None (INT)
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
