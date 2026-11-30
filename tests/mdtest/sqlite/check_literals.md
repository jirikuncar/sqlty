# Literal values from CHECK constraints

A SQLite column limited by `CHECK (col IN (...))` is a `typing.Literal` of the listed
values, as in PostgreSQL.

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE person (
    id INTEGER PRIMARY KEY,
    has_pets CHAR(1) NOT NULL CHECK (has_pets IN ('Y', 'N')),
    status TEXT CHECK (status = 'new' OR status = 'done'),
    level INTEGER,
    CHECK (level IN (1, 2))
);
```

```sql
SELECT has_pets, status, level FROM person
-- columns: has_pets: typing.Literal['Y', 'N'] (CHAR(1))
-- columns: status: typing.Literal['new', 'done'] | None (TEXT)
-- columns: level: typing.Literal[1, 2] | None (INT)
```
