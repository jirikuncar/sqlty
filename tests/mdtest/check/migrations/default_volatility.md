# Functions a new column's default calls

PostgreSQL stores a non-volatile default once and fills existing rows from it, but computes a
volatile one for every row, rewriting the table. `table-rewrite` reports a default that calls a
volatile function; `unknown-default-volatility` reports one that calls a function SQLTy cannot
classify.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY);
CREATE TABLE aliases (t TSQUERY, s TSQUERY);
CREATE FUNCTION fixed_code() RETURNS TEXT LANGUAGE sql IMMUTABLE AS $$ SELECT 'x' $$;
CREATE FUNCTION public.today_code() RETURNS TEXT LANGUAGE plpgsql STABLE AS $$ BEGIN RETURN 'x'; END $$;
CREATE FUNCTION next_code() RETURNS TEXT LANGUAGE plpgsql AS $$ BEGIN RETURN 'x'; END $$;
CREATE FUNCTION inlined_code() RETURNS TEXT LANGUAGE sql AS $$ SELECT 'x' $$;
CREATE FUNCTION returned_code() RETURNS TEXT RETURN 'x';
CREATE FUNCTION atomic_code() RETURNS TEXT BEGIN ATOMIC SELECT 'x'; END;
CREATE FUNCTION quoted_code() RETURNS TEXT AS 'SELECT 1' LANGUAGE 'sql';
CREATE FUNCTION app.encrypt(t TEXT) RETURNS BYTEA LANGUAGE plpgsql AS $$ BEGIN RETURN 'x'; END $$;
CREATE FUNCTION app.fixed_code() RETURNS TEXT LANGUAGE plpgsql IMMUTABLE AS $$ BEGIN RETURN 'x'; END $$;
```

## A function SQLTy does not know

```sql migration
SET lock_timeout = '1s';
-- error: [unknown-default-volatility] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while adding `code` may rewrite it: its default calls make_code(), which SQLTy cannot classify; declare it IMMUTABLE or STABLE in a migration, or add the column without the default, backfill in batches, then set the default"
ALTER TABLE users ADD COLUMN code TEXT DEFAULT make_code();
-- error: [unknown-default-volatility] "its default calls app.make_code(), which SQLTy cannot classify"
ALTER TABLE users ADD COLUMN app_code TEXT DEFAULT app.make_code();
-- error: [unknown-default-volatility] "its default calls make_code(), which SQLTy cannot classify"
ALTER TABLE users ADD COLUMN padded TEXT DEFAULT lpad(make_code(), 8, other_code());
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

## Overloads are judged by the number of arguments

`ts_rewrite(query, select)` runs a query and is volatile; `ts_rewrite(query, target,
substitute)` is immutable:

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "its default calls ts_rewrite(), which is volatile"
ALTER TABLE users ADD COLUMN q TSQUERY DEFAULT ts_rewrite('a'::TSQUERY, 'SELECT t, s FROM aliases');
```

```sql migration
SET lock_timeout = '1s';
-- error:
ALTER TABLE users ADD COLUMN q TSQUERY DEFAULT ts_rewrite('a'::TSQUERY, 'a'::TSQUERY, 'b'::TSQUERY);
```

## Extension functions in any schema

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "its default calls extensions.uuid_generate_v4(), which is volatile"
ALTER TABLE users ADD COLUMN t UUID DEFAULT extensions.uuid_generate_v4();
-- error: [table-rewrite] "its default calls pgp_sym_encrypt(), which is volatile"
ALTER TABLE users ADD COLUMN secret BYTEA DEFAULT pgp_sym_encrypt('x', 'key');
```

```sql migration
SET lock_timeout = '1s';
-- error:
ALTER TABLE users ADD COLUMN k UUID DEFAULT uuid_generate_v5(uuid_ns_url(), 'x');
ALTER TABLE users ADD COLUMN h BYTEA DEFAULT extensions.digest('x', 'sha256');
```

## Immutable and stable functions

```sql migration
SET lock_timeout = '1s';
-- error:
ALTER TABLE users ADD COLUMN created_at TIMESTAMPTZ DEFAULT now();
ALTER TABLE users ADD COLUMN updated_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP;
ALTER TABLE users ADD COLUMN stamped_at TIMESTAMPTZ DEFAULT CURRENT_TIMESTAMP(3);
ALTER TABLE users ADD COLUMN born DATE DEFAULT CURRENT_DATE;
ALTER TABLE users ADD COLUMN seen_at TIMESTAMPTZ DEFAULT pg_catalog.statement_timestamp();
ALTER TABLE users ADD COLUMN author TEXT DEFAULT CURRENT_USER;
ALTER TABLE users ADD COLUMN slug TEXT DEFAULT lower(coalesce(NULL, 'A'));
ALTER TABLE users ADD COLUMN pick TEXT DEFAULT greatest('a', nullif('b', ''));
ALTER TABLE users ADD COLUMN xid BIGINT DEFAULT txid_current();
ALTER TABLE users ADD COLUMN fixed TEXT DEFAULT fixed_code();
ALTER TABLE users ADD COLUMN today TEXT DEFAULT today_code();
ALTER TABLE users ADD COLUMN also_today TEXT DEFAULT public.today_code();
ALTER TABLE users ADD COLUMN app_fixed TEXT DEFAULT app.fixed_code();
ALTER TABLE users ADD COLUMN doc JSON DEFAULT json_array(1, 2);
ALTER TABLE users ADD COLUMN empty JSON DEFAULT json('{}');
ALTER TABLE users ADD COLUMN pair PAIR DEFAULT ROW(1, 2);
ALTER TABLE users ADD COLUMN tree XML DEFAULT xmlconcat('<a/>', '<b/>');
```

## A created function without a volatility is volatile

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "its default calls next_code(), which is volatile"
ALTER TABLE users ADD COLUMN next TEXT DEFAULT next_code();
```

A created function wins over an extension function of the same name:

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "its default calls app.encrypt(), which is volatile"
ALTER TABLE users ADD COLUMN secret BYTEA DEFAULT app.encrypt('x');
```

PostgreSQL may inline an SQL-language function and judge its body instead, so one not declared
`IMMUTABLE` or `STABLE` is unclassified:

```sql migration
SET lock_timeout = '1s';
-- error: [unknown-default-volatility] "its default calls inlined_code(), which SQLTy cannot classify"
ALTER TABLE users ADD COLUMN inlined TEXT DEFAULT inlined_code();
-- error: [unknown-default-volatility] "its default calls returned_code(), which SQLTy cannot classify"
ALTER TABLE users ADD COLUMN returned TEXT DEFAULT returned_code();
-- error: [unknown-default-volatility] "its default calls atomic_code(), which SQLTy cannot classify"
ALTER TABLE users ADD COLUMN atomic TEXT DEFAULT atomic_code();
-- error: [unknown-default-volatility] "its default calls quoted_code(), which SQLTy cannot classify"
ALTER TABLE users ADD COLUMN quoted TEXT DEFAULT quoted_code();
```

## A function an earlier statement creates

```sql migration
SET lock_timeout = '1s';
CREATE FUNCTION public.make_code() RETURNS TEXT LANGUAGE sql STABLE AS $$ SELECT 'x' $$;
-- error:
ALTER TABLE users ADD COLUMN code TEXT DEFAULT make_code();
CREATE OR REPLACE FUNCTION make_code() RETURNS TEXT LANGUAGE plpgsql VOLATILE AS $$ BEGIN RETURN 'x'; END $$;
-- error: [table-rewrite] "its default calls public.make_code(), which is volatile"
ALTER TABLE users ADD COLUMN other TEXT DEFAULT public.make_code();
```

## Not a new column on a table with rows

```sql migration
SET lock_timeout = '1s';
-- error:
ALTER TABLE users ALTER COLUMN id SET DEFAULT make_code()::BIGINT;
CREATE TABLE codes (id BIGINT);
ALTER TABLE codes ADD COLUMN code TEXT DEFAULT make_code();
```
