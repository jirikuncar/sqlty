# pg_catalog and information_schema

The common system relations are known without any schema file content.

```toml
[tool.sqlty]
dialect = "postgres"
```

## Without a schema file

The built-in relations are there even when the project has no schema.

```sql
SELECT relname, relnatts FROM pg_class
-- inferred: tuple[str, int]
```

## With a schema

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY);
```

`pg_catalog` is always searched, so its relations need no qualifier.

```sql
SELECT c.relname, c.relkind, c.reltuples, c.relhasindex FROM pg_class c
-- inferred: tuple[str, str, float, bool]

SELECT n.nspname, n.oid FROM pg_catalog.pg_namespace n
-- inferred: tuple[str, int]

SELECT a.attname, a.attnum, a.attnotnull
FROM pg_attribute a JOIN pg_class c ON c.oid = a.attrelid
WHERE c.relname = 'users'
-- inferred: tuple[str, int, bool]

SELECT typname, typtype, typlen FROM pg_type
-- inferred: tuple[str, str, int]

-- Every view of `pg_catalog` is known, generated from PostgreSQL 17 by
-- `scripts/refresh_pg_catalog.py`. PostgreSQL does not record whether a view column can
-- be NULL, so each one can.
SELECT l.pid, l.mode, l.granted, l.waitstart FROM pg_locks l
-- inferred: tuple[int | None, str | None, bool | None, datetime.datetime | None]

SELECT name, statement, parameter_types, prepare_time FROM pg_prepared_statements
-- inferred: tuple[str | None, str | None, list[str] | None, datetime.datetime | None]

SELECT relname, n_tup_ins, n_tup_upd FROM pg_stat_xact_user_tables
-- inferred: tuple[str | None, int | None, int | None]

-- The hash support functions, which PostgreSQL does not document, are typed from the
-- catalog: they bucket or shard rows.
SELECT hashtext('a'), hashtextextended('a', 0), hashint8extended(NULL, 0)
-- inferred: tuple[int, int, int | None]

-- `information_schema` is not on the search path: a bare `columns` is not the system view.
SELECT table_schema, table_name, table_type FROM information_schema.tables
-- inferred: tuple[str | None, str | None, str | None]

SELECT column_name, ordinal_position, is_nullable, data_type
FROM information_schema.columns WHERE table_name = 'users'
-- inferred: tuple[str | None, int | None, str | None, str | None]

SELECT column_name FROM columns
-- inferred: None
```

## Other dialects do not have them

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY);
```

```sql
SELECT relname FROM pg_class
-- inferred: None
```

## A user table named like a system relation

As in PostgreSQL, `pg_catalog` comes first on the search path, so a bare `pg_class`
is the system one; the user's is `public.pg_class`.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE pg_class (x INTEGER);
CREATE TABLE pg_orders (id INTEGER, total NUMERIC(10, 2));
```

```sql
SELECT relname FROM pg_class
-- inferred: tuple[str]

SELECT x FROM public.pg_class
-- inferred: tuple[int | None]

-- A table with a `pg_` prefix that is not a system relation is the user's:
SELECT id, total FROM pg_orders
-- inferred: tuple[int | None, decimal.Decimal | None]
```

## A user type named like a built-in one

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE DOMAIN name AS INTEGER;
CREATE TYPE mood AS ENUM ('sad', 'happy');
CREATE TABLE labels (id INTEGER PRIMARY KEY, label public.name NOT NULL, title name NOT NULL);
CREATE TABLE snapshot (LIKE pg_catalog.pg_namespace);
CREATE TABLE child () INHERITS (pg_catalog.pg_namespace);
CREATE TABLE information_schema.moods (feeling mood NOT NULL);
```

PostgreSQL searches `pg_catalog` first unless the `search_path` lists it, so an
unqualified name is the built-in type.

```sql
SELECT c.relname, l.label, l.title FROM pg_class c JOIN labels l ON l.id = c.relnatts
-- inferred: tuple[str, int, str]
```

```sql
SELECT s.nspname, c.nspname FROM snapshot s JOIN child c ON c.oid = s.oid WHERE s.nspname = 'x'
-- inferred: tuple[str, str]
```

```sql
SELECT oid FROM pg_class WHERE hashname(%s) = 1
-- inferred: tuple[int]
-- params: 1: str (NAME)
```

```sql
SELECT feeling FROM information_schema.moods
-- inferred: tuple[typing.Literal['sad', 'happy']]
```

## Configured types

A type set for a SQL type or a column applies to PostgreSQL's own relations too.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.types]
OID = "app.Oid"
"pg_class.relname" = "app.RelationName"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY);
```

```sql
SELECT oid, relname, relnatts FROM pg_class
-- inferred: tuple[app.Oid, app.RelationName, int]
```

## The same table in SQLite and MySQL

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE pg_orders (id INTEGER, total REAL);
CREATE TABLE pg_class (x INTEGER);
```

```sql
SELECT id, total FROM pg_orders
-- inferred: tuple[int | None, float | None]

SELECT x FROM pg_class
-- inferred: tuple[int | None]
```

```toml
[tool.sqlty]
dialect = "mysql"
schema = "schema.sql"
```

```sql
SELECT id, total FROM pg_orders
-- inferred: tuple[int | None, float | None]
```
