# PARTITION OF, INHERITS and LIKE

A table that comes from a parent, an `INHERITS` list or a `LIKE` copies its columns.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## PARTITION OF

A partition has the columns of its parent, including the ones added later.

`schema.sql`:

```sql
CREATE TABLE measurements (at TIMESTAMPTZ NOT NULL, value DOUBLE PRECISION) PARTITION BY RANGE (at);
CREATE TABLE measurements_2024 PARTITION OF measurements
    FOR VALUES FROM ('2024-01-01') TO ('2025-01-01');
CREATE TABLE measurements_rest PARTITION OF measurements DEFAULT;
ALTER TABLE measurements ADD COLUMN sensor TEXT;
```

```sql
SELECT * FROM measurements_2024
-- inferred: tuple[datetime.datetime, float | None, str | None]

SELECT sensor FROM measurements_rest
-- inferred: tuple[str | None]
```

## INHERITS

The child lists the parent's columns first, then its own. `ALTER TABLE ONLY` does not
reach children.

`schema.sql`:

```sql
CREATE TABLE cities (name TEXT, population INTEGER);
CREATE TABLE capitals (state CHAR(2)) INHERITS (cities);
ALTER TABLE cities ADD COLUMN elevation INTEGER;
CREATE TABLE towns (name TEXT);
CREATE TABLE ports (state TEXT) INHERITS (towns);
ALTER TABLE ONLY towns ADD COLUMN elevation INTEGER;
```

```sql
SELECT * FROM capitals
-- inferred: tuple[str | None, int | None, str | None, int | None]

SELECT * FROM ports
-- inferred: tuple[str | None, str | None]
```

## LIKE

`LIKE` copies the columns at that point; later changes to the source do not follow.
PostgreSQL builds the table from the column list in order
([CREATE TABLE](https://www.postgresql.org/docs/17/sql-createtable.html), `LIKE source_table`),
so the columns go where `LIKE` stands. A column the table declares keeps its name,
whatever it is.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
CREATE TABLE users_archive (LIKE users INCLUDING ALL, archived_at TIMESTAMPTZ);
ALTER TABLE users ADD COLUMN email TEXT;
CREATE TABLE a (k INTEGER NOT NULL);
CREATE TABLE b (y TEXT);
CREATE TABLE copy (LIKE a INCLUDING ALL, x INTEGER, LIKE b);
CREATE TABLE c (LIKE a, sqlty_like_0 TEXT);
```

```sql
SELECT * FROM users_archive
-- inferred: tuple[int, str | None, datetime.datetime | None]

SELECT * FROM copy
-- columns: k: int (INT)
-- columns: x: int | None (INT)
-- columns: y: str | None (TEXT)

SELECT * FROM c
-- columns: k: int (INT)
-- columns: sqlty_like_0: str | None (TEXT)
```

## The parent may come later, or never

A parent the schema never defines leaves the table known, but its columns are not, so
none is typed.

`schema.sql`:

```sql
CREATE TABLE capitals (state TEXT) INHERITS (cities);
CREATE TABLE copy (LIKE cities);
CREATE TABLE cities (name TEXT, population INTEGER);
CREATE TABLE orphans (state TEXT) INHERITS (nowhere);
CREATE TABLE orphan_copy (LIKE nowhere);
```

```sql
SELECT * FROM capitals
-- inferred: tuple[str | None, int | None, str | None]

SELECT * FROM copy
-- inferred: tuple[str | None, int | None]

SELECT state FROM orphans
-- inferred: None

SELECT * FROM orphan_copy
-- inferred: None
```
