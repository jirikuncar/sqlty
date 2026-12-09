# Composite types

A column of a composite type (`CREATE TYPE ... AS (...)`) is a `tuple` of its fields
in declaration order. Every field can be NULL: a composite field has no `NOT NULL`, unless
its type is a domain that rejects NULL.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE DOMAIN zip AS INT CHECK (VALUE > 0);
CREATE TYPE mood AS ENUM ('ok', 'sad');
CREATE TYPE address AS (street TEXT, city TEXT, code zip);
CREATE TYPE person AS (name TEXT, home address, feeling mood);
CREATE TABLE contacts (id INT PRIMARY KEY, home address NOT NULL, work address, past address[], who person);
```

## A composite column, nullable or not

```sql
SELECT home, work FROM contacts
-- columns: home: tuple[str | None, str | None, int | None] (ADDRESS)
-- columns: work: tuple[str | None, str | None, int | None] | None (ADDRESS)
```

## Nested composites and arrays of composites

```sql
SELECT past, who FROM contacts
-- columns: past: list[tuple[str | None, str | None, int | None]] | None (ARRAY<ADDRESS>)
-- columns: who: tuple[str | None, tuple[str | None, str | None, int | None] | None, typing.Literal['ok', 'sad'] | None] | None (PERSON)
```

## A row cast to the type, and a field of it

```sql
SELECT ROW('Main', 'Prague', 11000)::address AS a, (home).city AS city FROM contacts
-- columns: a: tuple[str | None, str | None, int | None] (ADDRESS)
-- columns: city: str | None (TEXT)
```

## A type override wins

```toml
[tool.sqlty.types]
ADDRESS = "str"
```

```sql
SELECT home FROM contacts
-- columns: home: str (ADDRESS)
```

## A renamed composite, and a domain over one

`schema.sql`:

```sql
CREATE TYPE pair AS (a INT, b TEXT);
CREATE TABLE t (p pair);
ALTER TYPE pair RENAME TO couple;
CREATE DOMAIN home AS couple;
CREATE TABLE u (h home);
```

```sql
SELECT p, h FROM t, u
-- columns: p: tuple[int | None, str | None] | None (COUPLE)
-- columns: h: tuple[int | None, str | None] | None (COUPLE)
```

## A field of a domain that rejects NULL

PostgreSQL checks a domain's `NOT NULL` and `CHECK (VALUE IS NOT NULL)` when it builds the
composite, so such a field is never NULL. A `CHECK` that a NULL passes, an `OR` arm and an
array of the domain leave it nullable.

`schema.sql`:

```sql
CREATE DOMAIN required AS INT NOT NULL;
CREATE DOMAIN checked AS TEXT CONSTRAINT present CHECK (VALUE IS NOT NULL AND VALUE <> '');
CREATE DOMAIN inherited AS required CHECK (VALUE > 0);
CREATE DOMAIN wrapped AS INT CHECK ((VALUE IS NOT NULL));
CREATE DOMAIN positive AS INT CHECK (VALUE > 0);
CREATE DOMAIN either AS INT CHECK (VALUE IS NOT NULL OR VALUE > 0);
CREATE DOMAIN defaulted AS INT DEFAULT NULL CHECK (VALUE > 0);
CREATE TYPE item AS (a required, b checked, c inherited, w wrapped, d positive, e either, f defaulted, g required[]);
CREATE TABLE items (it item NOT NULL);
```

```sql
SELECT it FROM items
-- columns: it: tuple[int, str, int, int, int | None, int | None, int | None, list[int] | None] (ITEM)
```

## A composite that contains itself

PostgreSQL rejects a composite that is a member of itself, directly, through an array, a
domain or another composite. Such a type, and a composite holding one, has no row type.

`schema.sql`:

```sql
CREATE TYPE node AS (child node[]);
CREATE TYPE a AS (x b);
CREATE TYPE b AS (y a);
CREATE DOMAIN d AS c;
CREATE TYPE c AS (x d, z INT);
CREATE TYPE holder AS (n node, z INT);
CREATE DOMAIN e AS f;
CREATE DOMAIN f AS e;
CREATE DOMAIN g AS undeclared;
CREATE TYPE loose AS (e e, g g);
CREATE TABLE t (n node, a a, c c, h holder, l loose);
```

```sql
SELECT n, a, c, h, l FROM t
-- columns: n: None (NODE)
-- columns: a: None (A)
-- columns: c: None (C)
-- columns: h: None (HOLDER)
-- columns: l: None (LOOSE)
```

### An override breaks the cycle

```toml
[tool.sqlty.types]
B = "mymod.B"
```

```sql
SELECT a FROM t
-- columns: a: tuple[mymod.B | None] | None (A)
```

### In SQLite

SQLite types a column by the affinity of its type name, as for any name it does not know.

```toml
[tool.sqlty]
dialect = "sqlite"
```

```sql
SELECT n, a, c, h, l FROM t
-- columns: n: float | None (NODE)
-- columns: a: float | None (A)
-- columns: c: float | None (C)
-- columns: h: float | None (HOLDER)
-- columns: l: tuple[float | None, float | None] | None (LOOSE)
```
