# Functions a new column's default calls

PostgreSQL stores a non-volatile default once and fills existing rows from it, but computes a
volatile one for every row, rewriting the table. `table-rewrite` reports a default that calls a
volatile function; `possibly-volatile-default` reports one that calls a function sqlty cannot
classify.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY);
CREATE FUNCTION fixed_code() RETURNS TEXT LANGUAGE sql IMMUTABLE AS $$ SELECT 'x' $$;
CREATE FUNCTION today_code() RETURNS TEXT LANGUAGE sql STABLE AS $$ SELECT 'x' $$;
CREATE FUNCTION next_code() RETURNS TEXT LANGUAGE plpgsql AS $$ BEGIN RETURN 'x'; END $$;
CREATE FUNCTION inlined_code() RETURNS TEXT LANGUAGE sql AS $$ SELECT 'x' $$;
```

## A function sqlty does not know

```sql migration
SET lock_timeout = '1s';
-- error: [possibly-volatile-default] "adding `code` may rewrite `users` under an ACCESS EXCLUSIVE lock: its default calls make_code(), which sqlty cannot classify"
ALTER TABLE users ADD COLUMN code TEXT DEFAULT make_code();
-- error: [possibly-volatile-default] "its default calls app.make_code(), which sqlty cannot classify"
ALTER TABLE users ADD COLUMN app_code TEXT DEFAULT app.make_code();
-- error: [possibly-volatile-default] "its default calls make_code(), which sqlty cannot classify"
ALTER TABLE users ADD COLUMN padded TEXT DEFAULT lpad(make_code(), 8, '0');
```

## Volatile built-ins

Every built-in whose overloads PostgreSQL marks VOLATILE, not only the usual generators:

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "its default calls uuidv7(), which is volatile, so each row gets its own value"
ALTER TABLE users ADD COLUMN token UUID DEFAULT uuidv7();
-- error: [table-rewrite] "its default calls array_shuffle(), which is volatile"
ALTER TABLE users ADD COLUMN tags INT[] DEFAULT array_shuffle(ARRAY[1, 2]);
-- error: [table-rewrite] "its default calls gen_random_uuid(), which is volatile"
ALTER TABLE users ADD COLUMN ref TEXT DEFAULT make_code() || gen_random_uuid()::TEXT;
```

## Immutable and stable functions

```sql migration
SET lock_timeout = '1s';
-- error:
ALTER TABLE users ADD COLUMN created_at TIMESTAMPTZ DEFAULT now();
ALTER TABLE users ADD COLUMN updated_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP;
ALTER TABLE users ADD COLUMN seen_at TIMESTAMPTZ DEFAULT pg_catalog.statement_timestamp();
ALTER TABLE users ADD COLUMN author TEXT DEFAULT CURRENT_USER;
ALTER TABLE users ADD COLUMN slug TEXT DEFAULT lower(coalesce(NULL, 'A'));
ALTER TABLE users ADD COLUMN xid BIGINT DEFAULT txid_current();
ALTER TABLE users ADD COLUMN fixed TEXT DEFAULT fixed_code();
ALTER TABLE users ADD COLUMN today TEXT DEFAULT today_code();
```

## A created function without a volatility is volatile

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "its default calls next_code(), which is volatile"
ALTER TABLE users ADD COLUMN next TEXT DEFAULT next_code();
```

PostgreSQL may inline a `LANGUAGE sql` function and judge its body instead, so one not declared
`IMMUTABLE` or `STABLE` is unclassified:

```sql migration
SET lock_timeout = '1s';
-- error: [possibly-volatile-default] "its default calls inlined_code(), which sqlty cannot classify"
ALTER TABLE users ADD COLUMN inlined TEXT DEFAULT inlined_code();
```

## A function an earlier migration creates

```sql migration
SET lock_timeout = '1s';
CREATE FUNCTION make_code() RETURNS TEXT LANGUAGE sql STABLE AS $$ SELECT 'x' $$;
-- error:
ALTER TABLE users ADD COLUMN code TEXT DEFAULT make_code();
CREATE OR REPLACE FUNCTION make_code() RETURNS TEXT LANGUAGE plpgsql VOLATILE AS $$ BEGIN RETURN 'x'; END $$;
-- error: [table-rewrite] "its default calls make_code(), which is volatile"
ALTER TABLE users ADD COLUMN other TEXT DEFAULT make_code();
```

## A built-in whose overloads differ

```sql migration
SET lock_timeout = '1s';
-- error: [possibly-volatile-default] "its default calls ts_rewrite(), which sqlty cannot classify"
ALTER TABLE users ADD COLUMN query TSQUERY DEFAULT ts_rewrite('a'::TSQUERY, 'SELECT t, s FROM aliases');
```

## Not a new column on a table with rows

```sql migration
SET lock_timeout = '1s';
-- error:
ALTER TABLE users ALTER COLUMN id SET DEFAULT make_code()::BIGINT;
CREATE TABLE codes (id BIGINT);
ALTER TABLE codes ADD COLUMN code TEXT DEFAULT make_code();
```
