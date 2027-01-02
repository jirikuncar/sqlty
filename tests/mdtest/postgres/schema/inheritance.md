# PARTITION OF, INHERITS and LIKE

A table that comes from a parent, an `INHERITS` list or a `LIKE` copies its columns.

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
reach children; `ALTER TABLE name*`, the old spelling of the default, does.

`schema.sql`:

```sql
CREATE TABLE cities (name TEXT, population INTEGER);
CREATE TABLE capitals (state CHAR(2)) INHERITS (cities);
ALTER TABLE cities ADD COLUMN elevation INTEGER;
CREATE TABLE towns (name TEXT);
CREATE TABLE ports (state TEXT) INHERITS (towns);
ALTER TABLE ONLY towns ADD COLUMN elevation INTEGER;
CREATE TABLE docks (berth INTEGER) INHERITS (ports);
ALTER TABLE ports* ADD COLUMN depth INTEGER;
ALTER TABLE ports* RENAME COLUMN state TO region;
CREATE TABLE "a*" (a INTEGER);
CREATE TABLE "a" (x INTEGER);
ALTER TABLE "a*" ADD COLUMN b TEXT;
CREATE TABLE "my t" (a INTEGER);
ALTER TABLE "my t" /* all */ * ADD COLUMN b TEXT;
```

```sql
SELECT * FROM capitals
-- inferred: tuple[str | None, int | None, str | None, int | None]

SELECT * FROM ports
-- columns: name: str | None (TEXT)
-- columns: region: str | None (TEXT)
-- columns: depth: int | None (INT)

SELECT * FROM docks
-- columns: name: str | None (TEXT)
-- columns: region: str | None (TEXT)
-- columns: berth: int | None (INT)
-- columns: depth: int | None (INT)

-- A `*` inside a quoted name is part of the name:
SELECT * FROM "a*"
-- inferred: tuple[int | None, str | None]

SELECT * FROM "a"
-- inferred: tuple[int | None]

SELECT * FROM "my t"
-- inferred: tuple[int | None, str | None]
```

## A read returns the rows of the children

`FROM parent` also reads the tables that inherit from it, and a child can drop the `NOT NULL` it
inherited. `FROM ONLY parent` reads the parent alone. A partition cannot drop it.

`schema.sql`:

```sql
CREATE TABLE refs (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE top (x INTEGER NOT NULL, y INTEGER NOT NULL);
CREATE TABLE middle () INHERITS (top);
CREATE TABLE bottom () INHERITS (middle);
CREATE VIEW v AS SELECT x, y FROM top;
CREATE VIEW own AS SELECT x FROM ONLY top;
CREATE FUNCTION tops() RETURNS SETOF top LANGUAGE sql AS 'SELECT * FROM top';
ALTER TABLE bottom ALTER COLUMN x DROP NOT NULL;
CREATE TABLE loose (z INTEGER);
CREATE TABLE looser () INHERITS (loose);
ALTER TABLE ONLY loose ALTER COLUMN z SET NOT NULL;
CREATE TABLE keyed (ref INTEGER NOT NULL REFERENCES refs);
CREATE TABLE unkeyed () INHERITS (keyed);
CREATE VIEW joined AS SELECT refs.name FROM keyed LEFT JOIN refs ON refs.id = keyed.ref;
CREATE TABLE parted (ref INTEGER NOT NULL REFERENCES refs) PARTITION BY LIST (ref);
CREATE TABLE part PARTITION OF parted DEFAULT;
```

```sql
SELECT x, y FROM top
-- inferred: tuple[int | None, int]

SELECT * FROM top*
-- inferred: tuple[int | None, int]

SELECT x FROM middle
-- inferred: tuple[int | None]

SELECT x, y FROM v
-- inferred: tuple[int | None, int]

SELECT x FROM tops()
-- inferred: tuple[int | None]

SELECT z FROM loose
-- inferred: tuple[int | None]

UPDATE top SET y = 1 RETURNING x
-- inferred: tuple[int | None]

SELECT refs.name FROM keyed LEFT JOIN refs ON refs.id = keyed.ref
-- inferred: tuple[str | None]

SELECT name FROM joined
-- inferred: tuple[str | None]

-- The parent's own rows keep its `NOT NULL`:
SELECT x FROM ONLY top
-- inferred: tuple[int]

SELECT * FROM ONLY (top)
-- inferred: tuple[int, int]

SELECT x FROM own
-- inferred: tuple[int]

INSERT INTO top (x, y) VALUES (1, 2) RETURNING x
-- inferred: tuple[int]

SELECT refs.name FROM parted LEFT JOIN refs ON refs.id = parted.ref
-- inferred: tuple[str]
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
