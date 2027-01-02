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

CREATE TABLE left_by (a INTEGER NOT NULL);
CREATE TABLE leaver () INHERITS (left_by);
ALTER TABLE leaver NO INHERIT left_by;
ALTER TABLE leaver ALTER COLUMN a DROP NOT NULL;
CREATE TABLE shrunk (a INTEGER NOT NULL) PARTITION BY LIST (a);
CREATE TABLE detached PARTITION OF shrunk DEFAULT;
ALTER TABLE shrunk DETACH PARTITION detached;
ALTER TABLE detached ALTER COLUMN a DROP NOT NULL;
CREATE TABLE remade (a INTEGER NOT NULL);
CREATE TABLE gone () INHERITS (remade);
ALTER TABLE gone ALTER COLUMN a DROP NOT NULL;
DROP TABLE remade CASCADE;
CREATE TABLE remade (a INTEGER NOT NULL);
CREATE TABLE joined_by (a INTEGER NOT NULL);
CREATE TABLE joiner (a INTEGER NOT NULL);
ALTER TABLE joiner INHERIT joined_by;
ALTER TABLE joiner ALTER COLUMN a DROP NOT NULL;
CREATE TABLE renamed (a INTEGER NOT NULL);
CREATE TABLE renamed_child () INHERITS (renamed);
CREATE TABLE dropped_child () INHERITS (renamed);
DROP TABLE dropped_child;
ALTER TABLE renamed RENAME TO named;
ALTER TABLE renamed_child RENAME TO named_child;
ALTER TABLE named_child ALTER COLUMN a DROP NOT NULL;
CREATE TABLE computed (a INTEGER NOT NULL, g INTEGER GENERATED ALWAYS AS (a + 1) STORED);
CREATE TABLE computed_child () INHERITS (computed);
ALTER TABLE computed_child ALTER COLUMN a DROP NOT NULL;
CREATE TABLE checked (a INTEGER CHECK (a IS NOT NULL) NO INHERIT);
CREATE TABLE unchecked () INHERITS (checked);

CREATE TABLE solo (s TEXT NOT NULL CHECK (s IN ('a', 'b')) NO INHERIT);
ALTER TABLE solo ADD COLUMN n TEXT CHECK (n IN ('x')) NO INHERIT;
CREATE TABLE listed (s TEXT NOT NULL CHECK (s IN ('a', 'b')) NO INHERIT);
CREATE TABLE unlisted () INHERITS (listed);
ALTER TABLE listed ADD CONSTRAINT s_a CHECK (s IN ('a')) NO INHERIT;
CREATE VIEW over_listed AS SELECT s FROM listed;
CREATE SCHEMA app;
CREATE TABLE app.parent (a INTEGER NOT NULL);
CREATE TABLE elsewhere () INHERITS (app.parent);
ALTER TABLE elsewhere ALTER COLUMN a DROP NOT NULL;
DROP SCHEMA app CASCADE;
CREATE SCHEMA app;
CREATE TABLE app.parent (a INTEGER NOT NULL);
CREATE TABLE keyed_by (a INTEGER NOT NULL REFERENCES refs);
ALTER TABLE detached ALTER COLUMN a SET NOT NULL;
ALTER TABLE detached INHERIT keyed_by;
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

SELECT g FROM ONLY computed
-- inferred: tuple[int]

SELECT g FROM computed
-- inferred: tuple[int | None]

SELECT a FROM checked
-- inferred: tuple[int | None]

-- The children are those the schema ends with:
SELECT a FROM left_by
-- inferred: tuple[int]

SELECT a FROM shrunk
-- inferred: tuple[int]

SELECT a FROM remade
-- inferred: tuple[int]

SELECT a FROM joined_by
-- inferred: tuple[int | None]

SELECT a FROM named
-- inferred: tuple[int | None]

SELECT s, n FROM solo
-- inferred: tuple[typing.Literal['a', 'b'], typing.Literal['x'] | None]

-- A `CHECK ... NO INHERIT` does not hold for the children:
SELECT s FROM listed
-- inferred: tuple[str]

SELECT s FROM unlisted
-- inferred: tuple[str]

SELECT s FROM over_listed
-- inferred: tuple[str]

SELECT a FROM app.parent
-- inferred: tuple[int]

SELECT refs.name FROM keyed_by LEFT JOIN refs ON refs.id = keyed_by.a
-- inferred: tuple[str | None]
```

## A child keeps the columns it declared

`DROP COLUMN` on the parent drops a child's column only if the child inherited it, and no other
parent of the child still has it.

`schema.sql`:

```sql
CREATE TABLE parent (a INTEGER NOT NULL, b INTEGER NOT NULL);
CREATE TABLE inherits (c INTEGER) INHERITS (parent);
CREATE TABLE declares (b INTEGER PRIMARY KEY) INHERITS (parent);
CREATE TABLE joins (a INTEGER NOT NULL, b INTEGER NOT NULL);
CREATE TABLE refers (b INTEGER NOT NULL REFERENCES declares (b));
ALTER TABLE joins INHERIT parent;
ALTER TABLE parent ADD COLUMN d INTEGER;
ALTER TABLE parent DROP COLUMN b, DROP COLUMN d;
CREATE TABLE left_parent (x INTEGER NOT NULL);
CREATE TABLE right_parent (x INTEGER NOT NULL, y INTEGER NOT NULL, z TEXT NOT NULL);
CREATE TABLE both_parents () INHERITS (left_parent, right_parent);
ALTER TABLE both_parents NO INHERIT left_parent;
ALTER TABLE right_parent DROP COLUMN x;
CREATE TABLE alone () INHERITS (right_parent);
ALTER TABLE alone NO INHERIT right_parent;
ALTER TABLE right_parent DROP COLUMN y;
CREATE TABLE top (x INTEGER NOT NULL);
CREATE TABLE middle (x INTEGER NOT NULL) INHERITS (top);
CREATE TABLE bottom () INHERITS (middle);
CREATE TABLE one (x INTEGER NOT NULL);
CREATE TABLE two (x INTEGER NOT NULL, y TEXT NOT NULL);
CREATE TABLE of_two () INHERITS (one, two);
ALTER TABLE top DROP COLUMN x;
ALTER TABLE one DROP COLUMN x;
CREATE TABLE late (w INTEGER NOT NULL);
CREATE TABLE later (v INTEGER NOT NULL);
CREATE TABLE from_late () INHERITS (late, later);
ALTER TABLE from_late NO INHERIT late;
ALTER TABLE later ADD COLUMN w INTEGER NOT NULL;
ALTER TABLE later DROP COLUMN w;
```

```sql
SELECT * FROM inherits
-- inferred: tuple[int, int | None]

SELECT * FROM declares
-- inferred: tuple[int, int]

SELECT a, b FROM joins
-- inferred: tuple[int, int]

SELECT * FROM alone
-- inferred: tuple[int, str]

SELECT * FROM bottom
-- inferred: tuple[int]

SELECT * FROM of_two
-- inferred: tuple[int, str]

SELECT * FROM from_late
-- inferred: tuple[int, int]

SELECT * FROM both_parents
-- inferred: tuple[str]

SELECT declares.a FROM refers LEFT JOIN declares ON declares.b = refers.b
-- inferred: tuple[int]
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
CREATE TABLE villages (name TEXT);
ALTER TABLE villages INHERIT places;
CREATE TABLE places (name TEXT NOT NULL);
CREATE TABLE orphans (state TEXT) INHERITS (nowhere);
CREATE TABLE orphan_copy (LIKE nowhere);
```

```sql
SELECT * FROM capitals
-- inferred: tuple[str | None, int | None, str | None]

SELECT * FROM copy
-- inferred: tuple[str | None, int | None]

SELECT name FROM places
-- inferred: tuple[str | None]

SELECT state FROM orphans
-- inferred: None

SELECT * FROM orphan_copy
-- inferred: None
```
