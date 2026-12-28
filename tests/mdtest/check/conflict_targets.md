# `ON CONFLICT` targets

The columns of an `ON CONFLICT` target choose the unique index that detects the conflict. With
none on exactly those columns PostgreSQL says `there is no unique or exclusion constraint
matching the ON CONFLICT specification`, and only when it plans the query, so preparing it is
not enough to notice.

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

## The target needs a unique index on exactly its columns

`schema.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, email TEXT UNIQUE, org INT, name TEXT, slug TEXT, deleted BOOLEAN);
ALTER TABLE users ADD CONSTRAINT users_org_name UNIQUE (org, name);
CREATE UNIQUE INDEX users_slug ON users (slug) WHERE deleted IS NULL;
CREATE UNIQUE INDEX users_lower ON users (lower(name));
CREATE INDEX users_name ON users (name);
```

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT (name)`: `users` has no unique index on exactly these columns"
a = SQL("--sql\nINSERT INTO users (id, name) VALUES (1, 'a') ON CONFLICT (name) DO NOTHING")
# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT (org)`: `users` has no unique index on exactly these columns"
b = SQL("--sql\nINSERT INTO users (id, org) VALUES (1, 2) ON CONFLICT (org) DO UPDATE SET name = 'b'")
# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT (id, email)`: `users` has no unique index on exactly these columns"
c = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (id, email) DO NOTHING")
# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT (slug)`: the unique index of `users` on these columns is partial, so the target must repeat its `WHERE`"
d = SQL("--sql\nINSERT INTO users (id, slug) VALUES (1, 'a') ON CONFLICT (slug) DO NOTHING")
# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT (name)`: `users` has no unique index on exactly these columns"
e = SQL("--sql\nINSERT INTO users (id, name) VALUES (1, 'a') ON CONFLICT (name) WHERE deleted IS NULL DO NOTHING")
# error: [unknown-column] "column `nope` does not exist in `users`"
f = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (nope) DO NOTHING")
# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT (org)`: `users` has no unique index on exactly these columns"
g = SQL("--sql\nWITH made AS (INSERT INTO users (id, org) VALUES (1, 2) ON CONFLICT (org) DO NOTHING RETURNING id) SELECT id FROM made")

h1 = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (id) DO NOTHING")
h2 = SQL("--sql\nINSERT INTO users AS u (id) VALUES (1) ON CONFLICT (EMAIL) DO UPDATE SET name = u.name")
h3 = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (name, org) DO NOTHING")
h4 = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (id, id) DO NOTHING")
h5 = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (slug) WHERE deleted IS NULL DO NOTHING")
h6 = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT ON CONSTRAINT users_org_name DO NOTHING")
h7 = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT DO NOTHING")
# error:
```

## `DO UPDATE` needs a target

PostgreSQL: `ON CONFLICT DO UPDATE requires inference specification or constraint name`.

`schema.sql`:

```sql
CREATE TABLE t (id INT);
```

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT DO UPDATE` without the columns or constraint that conflict"
a = SQL("--sql\nINSERT INTO t (id) VALUES (1) ON CONFLICT DO UPDATE SET id = 2")
```

## Keys follow the migrations

`schema.sql`:

```sql
CREATE TABLE dumped (id INT NOT NULL, code TEXT NOT NULL, old TEXT, ref TEXT);
ALTER TABLE ONLY dumped ADD CONSTRAINT dumped_pkey PRIMARY KEY (id);
CREATE UNIQUE INDEX CONCURRENTLY IF NOT EXISTS dumped_code ON public.dumped USING btree (code) INCLUDE (ref) WITH (fillfactor = 70);
CREATE UNIQUE INDEX dumped_old ON dumped (old);
DROP INDEX dumped_old;
ALTER TABLE dumped RENAME COLUMN code TO sku;
CREATE UNIQUE INDEX dumped_ref ON dumped (ref) NULLS NOT DISTINCT;
ALTER TABLE dumped ADD COLUMN serial TEXT UNIQUE;
ALTER TABLE dumped ADD COLUMN tag TEXT;
CREATE UNIQUE INDEX dumped_tag ON dumped (tag COLLATE "C");
```

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT (old)`: `dumped` has no unique index on exactly these columns"
a = SQL("--sql\nINSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (old) DO NOTHING")
b = SQL("--sql\nINSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (id) DO NOTHING")
c = SQL("--sql\nINSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (sku) DO NOTHING")
d = SQL("--sql\nINSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (ref) DO NOTHING")
e = SQL("--sql\nINSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (serial) DO NOTHING")
f = SQL("--sql\nINSERT INTO dumped (id, sku) VALUES (1, 'a') ON CONFLICT (tag) DO NOTHING")
# error:
```

## An index dropped concurrently is gone

`DROP INDEX CONCURRENTLY` removes the index like a plain `DROP INDEX`, so a query that still
relies on it fails once the migration has run. PostgreSQL refuses to drop a constraint's index.

`schema.sql`:

```sql
CREATE TABLE customers (id BIGINT PRIMARY KEY, email TEXT, phone TEXT, code TEXT, slug TEXT, vat TEXT);
CREATE UNIQUE INDEX customers_email ON customers (email);
CREATE UNIQUE INDEX customers_phone ON customers (phone);
CREATE UNIQUE INDEX customers_code ON customers (code);
CREATE UNIQUE INDEX customers_slug ON customers (slug);
DROP INDEX CONCURRENTLY customers_email;
DROP INDEX CONCURRENTLY IF EXISTS public."customers_phone" RESTRICT;
DROP INDEX CONCURRENTLY IF EXISTS never_existed;
DROP INDEX CONCURRENTLY customers_slug;
ALTER TABLE customers ADD CONSTRAINT customers_vat UNIQUE (vat);
DROP INDEX CONCURRENTLY customers_vat;
CREATE UNIQUE INDEX CONCURRENTLY customers_slug ON customers (slug);
```

```python
from sqlty import SQL

# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT (email)`: `customers` has no unique index on exactly these columns"
a = SQL("--sql\nINSERT INTO customers (id) VALUES (1) ON CONFLICT (email) DO NOTHING")
# error: [rejected-query] "PostgreSQL rejects `ON CONFLICT (phone)`: `customers` has no unique index on exactly these columns"
b = SQL("--sql\nINSERT INTO customers (id) VALUES (1) ON CONFLICT (phone) DO NOTHING")
c = SQL("--sql\nINSERT INTO customers (id) VALUES (1) ON CONFLICT (code) DO NOTHING")
d = SQL("--sql\nINSERT INTO customers (id) VALUES (1) ON CONFLICT (slug) DO NOTHING")
e = SQL("--sql\nINSERT INTO customers (id) VALUES (1) ON CONFLICT (vat) DO NOTHING")
# error:
```

## Tables whose keys are not all known

A partition has the unique indexes of its parent, a `LIKE` copy those of its source with
`INCLUDING INDEXES`, `DROP CONSTRAINT` names a key the schema left unnamed, and a `DO` block may add one to any table
it names.

`schema.sql`:

```sql
CREATE TABLE parent (id INT, day DATE, UNIQUE (id, day)) PARTITION BY RANGE (day);
CREATE TABLE part PARTITION OF parent FOR VALUES FROM ('2026-01-01') TO ('2027-01-01');
CREATE TABLE copied (LIKE parent INCLUDING ALL);
CREATE TABLE dropped (id INT, UNIQUE (id));
ALTER TABLE dropped DROP CONSTRAINT dropped_something;
CREATE TABLE operators (id INT, name TEXT);
CREATE UNIQUE INDEX operators_name ON operators (name text_pattern_ops NULLS FIRST, (id + ));
CREATE TABLE only_index (id INT);
CREATE UNIQUE INDEX only_index_id ON ONLY only_index (id);
CREATE TABLE attached (id INT, day DATE);
ALTER TABLE parent ATTACH PARTITION attached FOR VALUES FROM ('2027-01-01') TO ('2028-01-01');
CREATE TABLE blocked (id INT, day DATE);
DO $$ BEGIN ALTER TABLE blocked ADD CONSTRAINT blocked_id UNIQUE (id); EXCEPTION WHEN duplicate_object THEN NULL; END $$;
CREATE TABLE excluded_range (id INT UNIQUE, during TSRANGE, EXCLUDE USING gist (during WITH &&) WHERE (id > 0));
CREATE TABLE altered (id INT);
ALTER TABLE altered ADD CONSTRAINT altered_id UNIQUE (id) USING INDEX TABLESPACE fast;
CREATE VIEW seen AS SELECT id, day FROM parent;
```

```python
from sqlty import SQL

a = SQL("--sql\nINSERT INTO part (id, day) VALUES (1, '2026-02-01') ON CONFLICT (id, day) DO NOTHING")
b = SQL("--sql\nINSERT INTO copied (id, day) VALUES (1, '2026-02-01') ON CONFLICT (id, day) DO NOTHING")
c = SQL("--sql\nINSERT INTO dropped (id) VALUES (1) ON CONFLICT (id) DO NOTHING")
d = SQL("--sql\nINSERT INTO operators (id) VALUES (1) ON CONFLICT (name) DO NOTHING")
e = SQL("--sql\nINSERT INTO seen (id, day) VALUES (1, '2026-02-01') ON CONFLICT (id, day) DO NOTHING")
g = SQL("--sql\nINSERT INTO only_index (id) VALUES (1) ON CONFLICT (id) DO NOTHING")
h = SQL("--sql\nINSERT INTO attached (id) VALUES (1) ON CONFLICT (id, day) DO NOTHING")
i = SQL("--sql\nINSERT INTO excluded_range (id) VALUES (1) ON CONFLICT (id) DO NOTHING")
j = SQL("--sql\nINSERT INTO altered (id) VALUES (1) ON CONFLICT (id) DO NOTHING")
k = SQL("--sql\nINSERT INTO blocked (id) VALUES (1) ON CONFLICT (id) DO NOTHING")
# error: [unknown-table]
f = SQL("--sql\nINSERT INTO elsewhere (id) VALUES (1) ON CONFLICT (id) DO NOTHING")
# error:
```

## SQLite

SQLite says `ON CONFLICT clause does not match any PRIMARY KEY or UNIQUE constraint`. Its last
`ON CONFLICT` may leave out the target of `DO UPDATE`.

```toml
[tool.sqlty]
dialect = "sqlite"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT UNIQUE, name TEXT, slug TEXT, code TEXT);
CREATE UNIQUE INDEX users_slug ON users (slug) WHERE name IS NULL;
CREATE UNIQUE INDEX users_code ON users ('code');
```

```python
from sqlty import SQL

# error: [rejected-query] "SQLite rejects `ON CONFLICT (name)`: `users` has no unique index on exactly these columns"
a = SQL("--sql\nINSERT INTO users (id, name) VALUES (1, 'a') ON CONFLICT (name) DO NOTHING")
# error: [rejected-query] "SQLite rejects `ON CONFLICT (slug)`: the unique index of `users` on these columns is partial, so the target must repeat its `WHERE`"
b = SQL("--sql\nINSERT INTO users (id, slug) VALUES (1, 'a') ON CONFLICT (slug) DO NOTHING")
c = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (id) DO UPDATE SET name = 'b'")
d = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (email) DO NOTHING")
e = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (slug) WHERE name IS NULL DO NOTHING")
f = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT DO UPDATE SET name = 'b'")
g = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (rowid) DO NOTHING")
h = SQL("--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (code) DO NOTHING")
# error:
```

## Other databases

SQLTy does not follow `ALTER TABLE` in their schemas, so it does not know every key.

```toml
[tool.sqlty]
dialect = "duckdb"
```

`schema.sql`:

```sql
CREATE TABLE t (id INT, a INT);
ALTER TABLE t ADD PRIMARY KEY (id);
```

```python
from sqlty import SQL

a = SQL("--sql\nINSERT INTO t (id) VALUES (1) ON CONFLICT (id) DO NOTHING")
# error:
```
