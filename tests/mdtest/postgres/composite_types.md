# Composite types

A column of a composite type (`CREATE TYPE ... AS (...)`) is a `tuple` of its fields
in declaration order. Every field can be NULL: a composite field has no `NOT NULL`.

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
