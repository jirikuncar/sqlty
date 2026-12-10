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

## A renamed composite, a domain over one and a field of its old name

`schema.sql`:

```sql
CREATE TYPE pair AS (a INT, b TEXT);
CREATE TABLE t (p pair);
ALTER TYPE pair RENAME TO couple;
CREATE DOMAIN home AS couple;
CREATE TYPE wrapper AS (inner_pair pair);
CREATE TABLE u (h home, w wrapper);
```

```sql
SELECT p, h, w FROM t, u
-- columns: p: tuple[int | None, str | None] | None (COUPLE)
-- columns: h: tuple[int | None, str | None] | None (COUPLE)
-- columns: w: tuple[tuple[int | None, str | None] | None] | None (WRAPPER)
```

## Attributes added, dropped, retyped and renamed

`ALTER TYPE ... ADD/DROP/ALTER/RENAME ATTRIBUTE` changes the fields in place, as PostgreSQL
does: a new field goes last.

`schema.sql`:

```sql
CREATE TYPE point3 AS (x INT, y INT, z INT);
ALTER TYPE point3 ADD ATTRIBUTE label TEXT, DROP ATTRIBUTE IF EXISTS z;
ALTER TYPE point3 ALTER ATTRIBUTE x SET DATA TYPE BIGINT CASCADE;
ALTER TYPE point3 RENAME ATTRIBUTE /* was y */ y TO height;
CREATE TABLE shapes (p point3);
```

```sql
SELECT p, (p).height, (p).label FROM shapes
-- columns: p: tuple[int | None, int | None, str | None] | None (POINT3)
-- columns: height: int | None (INT)
-- columns: label: str | None (TEXT)
```

## A quoted attribute name

A quoted field name is a name, even when it spells a keyword:

`schema.sql`:

```sql
CREATE TYPE pair AS (a INT, b INT);
ALTER TYPE pair RENAME ATTRIBUTE a TO "attribute";
CREATE TABLE pairs (p pair);
```

```sql
SELECT (p)."attribute" FROM pairs
-- columns: attribute: int | None (INT)
```

## Attribute changes sqlty cannot follow

An attribute or type that does not exist, a type that is not composite and a statement that does
not parse leave the type unknown rather than guessed.

`schema.sql`:

```sql
CREATE TYPE missing AS (a INT);
ALTER TYPE missing DROP ATTRIBUTE nope;
CREATE TYPE retyped AS (a INT);
ALTER TYPE retyped ALTER ATTRIBUTE nope TYPE TEXT;
CREATE TYPE renamed AS (a INT);
ALTER TYPE renamed RENAME ATTRIBUTE nope TO b;
CREATE TYPE unsupported AS (a INT);
ALTER TYPE unsupported ALTER ATTRIBUTE a DROP NOT NULL;
CREATE TYPE mood AS ENUM ('ok');
ALTER TYPE mood ADD ATTRIBUTE a INT;
CREATE TYPE garbled AS (a INT);
ALTER TYPE garbled ADD ATTRIBUTE;
ALTER TYPE ghost ADD ATTRIBUTE a INT;
CREATE TABLE odd (m missing, r retyped, n renamed, u unsupported, o mood, g garbled);
```

```sql
SELECT m, r, n, u, o, g FROM odd
-- columns: m: None (MISSING)
-- columns: r: None (RETYPED)
-- columns: n: None (RENAMED)
-- columns: u: None (UNSUPPORTED)
-- columns: o: None (MOOD)
-- columns: g: None (GARBLED)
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

## A composite on a cycle

PostgreSQL rejects a composite type that contains itself, directly, through another type, a
domain or an array. sqlty types such a composite, and every composite on its cycle, as unknown.
A composite that only uses one is typed from its fields as usual, so it is unknown where that field is.

`schema.sql`:

```sql
CREATE TYPE n AS (child n);
CREATE TYPE a AS (x b);
CREATE TYPE b AS (y a);
CREATE DOMAIN d AS c;
CREATE TYPE c AS (x d);
CREATE TYPE l AS (x l[]);
CREATE TYPE outer_row AS (id INT, inner_row a);
CREATE TABLE t (n n, a a, c c, l l, o outer_row);
```

```sql
SELECT n, a, c, l, o FROM t
-- columns: n: None (N)
-- columns: a: None (A)
-- columns: c: None (C)
-- columns: l: None (L)
-- columns: o: None (OUTER_ROW)
```

### In SQLite

SQLite gives an unknown type name a Python type from its affinity.

```toml
[tool.sqlty]
dialect = "sqlite"
```

```sql
SELECT n, a, c, l, o FROM t
-- columns: n: float | None (N)
-- columns: a: float | None (A)
-- columns: c: float | None (C)
-- columns: l: float | None (L)
-- columns: o: tuple[int | None, float | None] | None (OUTER_ROW)
```
