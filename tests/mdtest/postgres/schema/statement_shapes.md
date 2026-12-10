# How the schema loader reads statements

Statements the loader reads by their words before a parser sees them: domains, constraints
sqlparser cannot hold, `SET search_path`, `LIKE`.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

## Domains name a base type and their checks

A domain's base type types its columns, in any spelling of the name; `CHECK (VALUE IN
(...))` limits the values, however the checks are spelled.

`schema.sql`:

```sql
CREATE DOMAIN app."p" AS numeric(5, 2) NOT NULL DEFAULT 0;
CREATE DOMAIN d text COLLATE "C" CHECK (VALUE <> '');
create domain a.b as numeric(5, 2) not null default 0;
CREATE DOMAIN choice text CHECK (VALUE IN ('a', 'b)')) CONSTRAINT c CHECK ((VALUE)::text <> 'x');
CREATE DOMAIN plain text NOT NULL;
CREATE DOMAIN nothing;
CREATE TABLE t (p app."p", q d, r a.b, s choice, u plain, v nothing);
```

```sql
SELECT * FROM t
-- columns: p: decimal.Decimal | None (DECIMAL(5, 2))
-- columns: q: str | None (TEXT)
-- columns: r: decimal.Decimal | None (DECIMAL(5, 2))
-- columns: s: typing.Literal['a', 'b)'] | None (TEXT)
-- columns: u: str | None (TEXT)
-- columns: v: None (NOTHING)
```

## Constraints are read without their text

A column keeps its type and `NOT NULL` whatever constraints follow it, and a table
without any is read as written.

`schema.sql`:

```sql
CREATE TABLE t (a INT CHECK (a > 0) NOT NULL, b INT REFERENCES u(id) ON DELETE SET NULL (b) NOT NULL, c TEXT, CONSTRAINT k CHECK (length(c) > 0), PRIMARY KEY (a));
CREATE TABLE plain (a INT, b TEXT);
CREATE TABLE odd (a INT, , CHECK (a > 0));
```

```sql
SELECT * FROM t
-- columns: a: int (INT)
-- columns: b: int (INT)
-- columns: c: str | None (TEXT)
```

```sql
SELECT * FROM plain
-- columns: a: int | None (INT)
-- columns: b: str | None (TEXT)
```

```sql
SELECT * FROM odd
-- columns: a: int | None (INT)
```

## search_path in its spellings

A `search_path` set empty leaves new tables in `public`; a statement that sets something else
and `SET search_path FROM CURRENT` keep the path as it was.

`schema.sql`:

```sql
SET search_path TO app, "$user", Public;
CREATE TABLE one (id int);
SET LOCAL search_path = 'a';
CREATE TABLE two (id int);
SET search_path TO DEFAULT;
CREATE TABLE three (id int);
SELECT pg_catalog.set_config('search_path', 'b, c', false);
CREATE TABLE four (id int);
SELECT pg_catalog.set_config('search_path', '', false);
CREATE TABLE five (id int);
SET search_path TO app;
SET application_name = 'sqlty';
CREATE TABLE six (id int);
SET search_path FROM CURRENT;
CREATE TABLE seven (id int);
```

```sql
SELECT * FROM app.one
-- columns: id: int | None (INT)
```

```sql
SELECT * FROM a.two
-- columns: id: int | None (INT)
```

```sql
SELECT * FROM public.three
-- columns: id: int | None (INT)
```

```sql
SELECT * FROM b.four
-- columns: id: int | None (INT)
```

```sql
SELECT * FROM public.five
-- columns: id: int | None (INT)
```

```sql
SELECT * FROM app.six
-- columns: id: int | None (INT)
```

```sql
SELECT * FROM app.seven
-- columns: id: int | None (INT)
```

## LIKE copies columns

`schema.sql`:

```sql
CREATE TABLE copy (LIKE app.a INCLUDING ALL, x int, LIKE b);
CREATE TABLE app.a (k int NOT NULL);
CREATE TABLE b (y text);
CREATE TABLE p PARTITION OF q DEFAULT;
CREATE TABLE q (id int) PARTITION BY LIST (id);
```

```sql
SELECT * FROM copy
-- columns: k: int (INT)
-- columns: x: int | None (INT)
-- columns: y: str | None (TEXT)
```

```sql
SELECT * FROM p
-- columns: id: int | None (INT)
```

## Views and tables named by their words

`schema.sql`:

```sql
CREATE OR REPLACE MATERIALIZED VIEW mv AS SELECT 1 AS x;
CREATE TABLE view (a INT);
```

```sql
SELECT * FROM mv
-- columns: x: int (None)
```

```sql
SELECT * FROM view
-- columns: a: int | None (INT)
```

## Column constraints the loader drops when the table does not parse

A table constraint sqlparser cannot read makes the loader drop every constraint and column
`CHECK` and `REFERENCES` clause (whatever follows it: schema-qualified targets, `MATCH`,
`ON DELETE` and `ON UPDATE` actions, `DEFERRABLE`, `INITIALLY`) before reading the columns.

`schema.sql`:

```sql
CREATE TABLE s1 (
    a INT CONSTRAINT c REFERENCES public.u (id) MATCH FULL ON DELETE SET NULL ON UPDATE NO ACTION DEFERRABLE INITIALLY DEFERRED DEFAULT 1,
    b INT REFERENCES u NOT DEFERRABLE NOT NULL,
    c INT CHECK (c > 0) NOT NULL,
    d INT CONSTRAINT k CHECK (d > 0),
    e INT REFERENCES app.u ON DELETE CASCADE ON UPDATE SET DEFAULT,
    f INT REFERENCES u (id) ON DELETE SET NULL (f),
    g INT CONSTRAINT r REFERENCES u,
    h INT CONSTRAINT c REFERENCES public.t (a) MATCH FULL ON UPDATE CASCADE DEFERRABLE INITIALLY DEFERRED DEFAULT 1,
    i INT REFERENCES u (a) NOT DEFERRABLE,
    CONSTRAINT bad NONSENSE GARBAGE (a)
);
```

```sql
SELECT * FROM s1
-- columns: a: int | None (INT)
-- columns: b: int (INT)
-- columns: c: int (INT)
-- columns: d: int | None (INT)
-- columns: e: int | None (INT)
-- columns: f: int | None (INT)
-- columns: g: int | None (INT)
-- columns: h: int | None (INT)
-- columns: i: int | None (INT)
```

## Temporal keys keep their columns NOT NULL

A `PRIMARY KEY` or `UNIQUE` constraint `WITHOUT OVERLAPS` (PostgreSQL 18) keys rows as an
ordinary one does, so a primary key makes its columns NOT NULL however it is added. A
`PERIOD` foreign key matches ranges, not equal values, so the loader leaves it out and keeps
the rest of the table.

`schema.sql`:

```sql
CREATE EXTENSION IF NOT EXISTS btree_gist;
CREATE TABLE rooms (id INT, valid_at DATERANGE, CONSTRAINT rooms_pk PRIMARY KEY (id, valid_at WITHOUT OVERLAPS));
CREATE TABLE seats (id INT, valid_at DATERANGE, label TEXT, UNIQUE (label, valid_at WITHOUT OVERLAPS));
ALTER TABLE seats ADD CONSTRAINT seats_pk PRIMARY KEY (id, valid_at WITHOUT OVERLAPS);
CREATE TABLE bookings (
    id INT,
    room_id INT,
    valid_at DATERANGE,
    note TEXT DEFAULT 'WITHOUT OVERLAPS',
    PRIMARY KEY (id, valid_at WITHOUT OVERLAPS),
    FOREIGN KEY (room_id, PERIOD valid_at) REFERENCES rooms (id, PERIOD valid_at)
);
CREATE TABLE buildings (id INT PRIMARY KEY);
CREATE TABLE stays (
    id INT,
    room_id INT REFERENCES buildings ON DELETE SET NULL (room_id),
    valid_at DATERANGE,
    PRIMARY KEY (id, valid_at WITHOUT OVERLAPS)
);
CREATE TABLE holds (LIKE seats, PRIMARY KEY (id, valid_at WITHOUT OVERLAPS));
CREATE TABLE visits (
    FOREIGN KEY (room_id, PERIOD valid_at) REFERENCES rooms (id, PERIOD valid_at),
    room_id INT NOT NULL,
    valid_at DATERANGE
);
```

```sql
SELECT id FROM rooms
-- inferred: tuple[int]

SELECT id, label FROM seats
-- inferred: tuple[int, str | None]

SELECT id, room_id, note FROM bookings
-- inferred: tuple[int, int | None, str | None]

SELECT id, room_id FROM stays
-- inferred: tuple[int, int | None]

SELECT id, label FROM holds
-- inferred: tuple[int, str | None]

SELECT room_id FROM visits
-- inferred: tuple[int]
```
