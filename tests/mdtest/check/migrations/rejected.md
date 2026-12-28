# Statements PostgreSQL refuses

`rejected-migration` reports a statement that fails on every database, empty ones included: a
drop or type change that a view or foreign key blocks, and a type change with no cast. The
errors quoted are PostgreSQL 16's.

`against.sql`:

```sql
CREATE TYPE mood AS ENUM ('ok', 'sad');
CREATE TABLE customers (id BIGINT PRIMARY KEY, email TEXT, name TEXT);
CREATE TABLE orders (id BIGINT PRIMARY KEY, customer_id BIGINT NOT NULL, parent_id BIGINT, legacy_ref TEXT, note TEXT, code VARCHAR(50), total NUMERIC(10, 2), paid BOOLEAN, tags TEXT[], mood mood);
ALTER TABLE orders ADD CONSTRAINT orders_customer FOREIGN KEY (customer_id) REFERENCES customers (id);
ALTER TABLE orders ADD CONSTRAINT orders_parent FOREIGN KEY (parent_id) REFERENCES orders (id);
CREATE VIEW order_refs AS SELECT id, legacy_ref, code FROM orders;
CREATE VIEW ref_ids AS SELECT id FROM order_refs;
CREATE VIEW customer_count AS SELECT count(*) AS n FROM customers;
```

## Dropping a column a view reads

`cannot drop column legacy_ref of table orders because other objects depend on it`.

```sql migration
SET lock_timeout = '1s';
-- error: [rejected-migration] "PostgreSQL refuses to drop `legacy_ref` of `orders`: view `order_refs` reads it, and 1 more object depends on it; drop them first, or add `CASCADE` to drop them too"
ALTER TABLE orders DROP COLUMN legacy_ref;
ALTER TABLE orders DROP COLUMN note;
```

## Dropping a column a foreign key references

The key of another table and one of the same table both count. A foreign key on the dropped
column itself goes with it.

```sql migration
SET lock_timeout = '1s';
-- error: [rejected-migration] "PostgreSQL refuses to drop `id` of `customers`: foreign key `orders_customer` of `orders` references it; drop the foreign key first, or add `CASCADE` to drop it too"
-- error: [drop-primary-key] "`customers` is left without a replica identity"
ALTER TABLE customers DROP COLUMN id;
-- error: [rejected-migration] "PostgreSQL refuses to drop `id` of `orders`: foreign key `orders_parent` of `orders` references it, and 2 more objects depend on it"
-- error: [drop-primary-key] "`orders` is left without a replica identity"
ALTER TABLE orders DROP COLUMN id;
ALTER TABLE orders DROP COLUMN parent_id;
```

## Dropping a table or a view

`count(*)` reads no column, but the view still needs its table.

```sql migration
SET lock_timeout = '1s';
-- error: [rejected-migration] "PostgreSQL refuses to drop `customers`: foreign key `orders_customer` of `orders` references it, and 1 more object depends on it; drop them first, or add `CASCADE` to drop them too"
DROP TABLE customers;
-- error: [rejected-migration] "PostgreSQL refuses to drop `orders`: view `order_refs` reads it, and 1 more object depends on it"
DROP TABLE IF EXISTS orders RESTRICT;
-- error: [rejected-migration] "PostgreSQL refuses to drop `order_refs`: view `ref_ids` reads it; drop or replace the view first, or add `CASCADE` to drop it too"
DROP VIEW order_refs;
```

## Dropping the dependents first

A foreign key between tables of one `DROP TABLE` and a view of one `DROP VIEW` do not count.

```sql migration
SET lock_timeout = '1s';
-- error:
DROP VIEW order_refs, ref_ids;
ALTER TABLE orders DROP COLUMN legacy_ref;
DROP VIEW customer_count;
DROP TABLE customers, orders;
```

## `CASCADE` drops them

The foreign key goes with the first statement, so the new table has none.

```sql migration
SET lock_timeout = '1s';
-- error:
DROP TABLE customers CASCADE;
CREATE TABLE customers (id BIGINT PRIMARY KEY);
DROP TABLE customers;
ALTER TABLE orders DROP COLUMN legacy_ref CASCADE;
ALTER TABLE orders DROP COLUMN code;
```

## Several actions in one statement

PostgreSQL runs the drops first, in written order, so a key dropped after the column still blocks
it, and then the type changes, so a view that a drop takes with it does not block one.

```sql migration
SET lock_timeout = '1s';
DROP VIEW order_refs, ref_ids;
-- error: [drop-primary-key] "`orders` is left without a replica identity"
ALTER TABLE orders DROP CONSTRAINT orders_parent, DROP COLUMN id;
```

```sql migration
SET lock_timeout = '1s';
DROP VIEW order_refs, ref_ids;
-- error: [rejected-migration] "PostgreSQL refuses to drop `id` of `orders`: foreign key `orders_parent` of `orders` references it; drop the foreign key first, or add `CASCADE` to drop it too"
-- error: [drop-primary-key] "`orders` is left without a replica identity"
ALTER TABLE orders DROP COLUMN id, DROP COLUMN parent_id;
```

```sql migration
SET lock_timeout = '1s';
-- error:
ALTER TABLE orders ALTER COLUMN code TYPE VARCHAR(80), DROP COLUMN legacy_ref CASCADE;
```

## Dependents that went another way

Dropping the referenced key with `CASCADE` drops the foreign key, a schema takes its views, and a
`DO` block may have dropped anything created before it.

```sql migration
SET lock_timeout = '1s';
-- error: [drop-primary-key] "`customers` is left without a replica identity"
ALTER TABLE customers DROP CONSTRAINT customers_pkey CASCADE;
ALTER TABLE customers DROP COLUMN id;
```

```sql migration
SET lock_timeout = '1s';
-- error:
CREATE SCHEMA reports;
CREATE VIEW reports.notes AS SELECT note FROM orders;
DROP SCHEMA reports CASCADE;
ALTER TABLE orders DROP COLUMN note;
DO $$ BEGIN DROP VIEW order_refs CASCADE; END $$;
ALTER TABLE orders DROP COLUMN legacy_ref;
```

```sql migration
SET lock_timeout = '1s';
DO $$ BEGIN NULL; END $$;
CREATE VIEW notes AS SELECT note FROM orders;
-- error: [rejected-migration] "PostgreSQL refuses to drop `note` of `orders`: view `notes` reads it"
ALTER TABLE orders DROP COLUMN note;
```

A primary key takes the views that group by it, and a dropped table its partitions.

```sql migration
CREATE TABLE plans (id BIGINT PRIMARY KEY, note TEXT);
CREATE VIEW plan_notes AS SELECT id, note FROM plans GROUP BY id;
ALTER TABLE plans DROP CONSTRAINT plans_pkey CASCADE;
ALTER TABLE plans DROP COLUMN note;
CREATE TABLE places (id BIGINT PRIMARY KEY);
CREATE TABLE visits (id BIGINT, place BIGINT) PARTITION BY RANGE (id);
CREATE TABLE visits_1 (id BIGINT, place BIGINT REFERENCES places);
ALTER TABLE visits ATTACH PARTITION visits_1 FOR VALUES FROM (1) TO (10);
DROP TABLE visits;
DROP TABLE places;
```

A `DO` block may also have changed the type of a column.

```sql migration
CREATE TABLE sizes (size TEXT);
DO $$ BEGIN ALTER TABLE sizes ALTER COLUMN size TYPE INTEGER USING size::integer; END $$;
ALTER TABLE sizes ALTER COLUMN size TYPE BIGINT;
```

## Names that change

A dependent keeps depending on a table, column, constraint or type through its rename.

```sql migration
SET lock_timeout = '1s';
DROP VIEW customer_count;
ALTER TABLE customers RENAME COLUMN id TO customer_id;
ALTER TABLE customers RENAME TO clients;
ALTER TABLE orders RENAME CONSTRAINT orders_customer TO orders_client;
-- error: [rejected-migration] "PostgreSQL refuses to drop `customer_id` of `clients`: foreign key `orders_client` of `orders` references it; drop the foreign key first"
ALTER TABLE clients DROP COLUMN customer_id;
```

```sql migration
SET lock_timeout = '1s';
DROP VIEW order_refs, ref_ids;
ALTER TABLE orders RENAME TO purchases;
ALTER TABLE purchases RENAME COLUMN id TO purchase_id;
-- error: [rejected-migration] "PostgreSQL refuses to drop `purchase_id` of `purchases`: foreign key `orders_parent` of `purchases` references it; drop the foreign key first"
ALTER TABLE purchases DROP COLUMN purchase_id;
```

A renamed view or one moved to another schema is no longer followed.

```sql migration
SET lock_timeout = '1s';
-- error:
ALTER VIEW ref_ids RENAME TO all_ids;
DROP VIEW all_ids;
CREATE SCHEMA reports;
ALTER VIEW order_refs SET SCHEMA reports;
DROP VIEW reports.order_refs;
ALTER TABLE orders DROP COLUMN legacy_ref;
```

## Which foreign key

Dropping a unique key with `CASCADE` drops the foreign keys that reference it, and only those. A
foreign key without a name has the one PostgreSQL gives it, `<table>_<columns>_fkey`; when that
is taken or too long, SQLTy does not name it.

```sql migration
CREATE TABLE plans (id BIGINT PRIMARY KEY, code TEXT, slug TEXT, CONSTRAINT plans_code UNIQUE (code), CONSTRAINT plans_slug UNIQUE (slug));
CREATE TABLE uses (code TEXT REFERENCES plans (code), slug TEXT CONSTRAINT uses_slug REFERENCES plans (slug), plan BIGINT REFERENCES plans, FOREIGN KEY (plan) REFERENCES plans (id));
ALTER TABLE uses DROP CONSTRAINT uses_slug CASCADE;
ALTER TABLE plans DROP COLUMN slug;
ALTER TABLE plans DROP CONSTRAINT plans_code CASCADE;
ALTER TABLE plans DROP COLUMN code;
ALTER TABLE uses DROP CONSTRAINT uses_plan_fkey;
-- error: [rejected-migration] "PostgreSQL refuses to drop `plans`: a foreign key of `uses` references it; drop the foreign key first, or add `CASCADE` to drop it too"
DROP TABLE plans;
```

## A materialized view and other schemas

```sql migration
CREATE SCHEMA crm;
SET search_path = crm;
CREATE TABLE people (id BIGINT PRIMARY KEY, name TEXT);
CREATE MATERIALIZED VIEW names AS SELECT name FROM people;
-- error: [rejected-migration] "PostgreSQL refuses to drop `crm.people`: materialized view `crm.names` reads it; drop the view first, or add `CASCADE` to drop it too"
DROP TABLE people;
```

## `CASCADE` of something else

A function, a type or an index may take a view, column or foreign key with it, so what was
created before it is not reported.

```sql migration
SET lock_timeout = '1s';
-- error:
CREATE FUNCTION shout(t TEXT) RETURNS TEXT LANGUAGE sql AS 'SELECT upper(t)';
CREATE VIEW shouted AS SELECT shout(note) AS note FROM orders;
DROP FUNCTION shout CASCADE;
ALTER TABLE orders DROP COLUMN note;
```

## Changing the type of a column a view reads

`cannot alter type of a column used by a view or rule`, even for a change that rewrites nothing
and with `USING`.

```sql migration
SET lock_timeout = '1s';
-- error: [rejected-migration] "PostgreSQL refuses to change the type of `code` of `orders`: view `order_refs` reads it, and 1 more object depends on it; drop them first and create them again after"
ALTER TABLE orders ALTER COLUMN code TYPE TEXT;
-- error: [rejected-migration] "PostgreSQL refuses to change the type of `code` of `orders`: view `order_refs` reads it"
ALTER TABLE orders ALTER COLUMN code TYPE TEXT USING code::text;
DROP VIEW ref_ids;
DROP VIEW order_refs;
ALTER TABLE orders ALTER COLUMN code TYPE TEXT;
CREATE VIEW order_refs AS SELECT id, legacy_ref, code FROM orders;
```

## A type with no cast

`column "note" cannot be cast automatically to type integer`. `table-rewrite` still names the
lock.

```sql migration
SET lock_timeout = '1s';
-- error: [rejected-migration] "PostgreSQL refuses to change `note` of `orders` from TEXT to INTEGER: no cast does it automatically; add `USING note::INTEGER`"
-- error: [table-rewrite] "while changing `note` to INTEGER rewrites it"
ALTER TABLE orders ALTER COLUMN note TYPE INTEGER;
-- error: [rejected-migration] "PostgreSQL refuses to change `paid` of `orders` from BOOLEAN to INTEGER"
-- error: [table-rewrite] "while changing `paid` to INTEGER rewrites it"
ALTER TABLE orders ALTER COLUMN paid TYPE INTEGER;
-- error: [rejected-migration] "PostgreSQL refuses to change `tags` of `orders` from TEXT[] to INTEGER[]"
-- error: [table-rewrite] "while changing `tags` to INTEGER[] rewrites it"
ALTER TABLE orders ALTER COLUMN tags TYPE INTEGER[];
```

## A conversion that does not exist

PostgreSQL has no cast from `BOOLEAN` to `TIMESTAMP` at all, so `USING paid::TIMESTAMP` fails too.

```sql migration
SET lock_timeout = '1s';
-- error: [rejected-migration] "PostgreSQL refuses to change `paid` of `orders` from BOOLEAN to TIMESTAMP: no cast does it; add a `USING` expression that converts it"
-- error: [table-rewrite] "while changing `paid` to TIMESTAMP rewrites it"
ALTER TABLE orders ALTER COLUMN paid TYPE TIMESTAMP;
```

## A view and a missing cast

Either stops the migration, so both are reported.

```sql migration
SET lock_timeout = '1s';
-- error: [rejected-migration] "PostgreSQL refuses to change the type of `legacy_ref` of `orders`: view `order_refs` reads it"
-- error: [rejected-migration] "PostgreSQL refuses to change `legacy_ref` of `orders` from TEXT to INTEGER"
-- error: [table-rewrite] "while changing `legacy_ref` to INTEGER rewrites it"
ALTER TABLE orders ALTER COLUMN legacy_ref TYPE INTEGER;
```

A default is not converted by `USING`, so the column loses it first. An array converts to a string type but to no other scalar, and only a string converts to an array.

```sql migration
CREATE TABLE lists (id SERIAL, names TEXT[], label TEXT, size INTEGER, kind mood);
-- error: [rejected-migration] "PostgreSQL refuses to change `names` of `lists` from TEXT[] to INTEGER: no cast does it"
ALTER TABLE lists ALTER COLUMN names TYPE INTEGER;
-- error: [rejected-migration] "add `USING label::TEXT[]`"
ALTER TABLE lists ALTER COLUMN label TYPE TEXT[];
-- error: [rejected-migration] "from mood to INTEGER: no cast does it; add"
ALTER TABLE lists ALTER COLUMN kind TYPE INTEGER;
-- error: [rejected-migration] "add `USING id::BOOLEAN` and drop the column's default first"
ALTER TABLE lists ALTER COLUMN id TYPE BOOLEAN;
CREATE TABLE more (names TEXT[], id BIGSERIAL, rank SMALLSERIAL);
ALTER TABLE more ALTER COLUMN names TYPE TEXT;
ALTER TABLE more ALTER COLUMN id TYPE INTEGER;
ALTER TABLE more ALTER COLUMN rank TYPE BIGINT;
```

## A cast that exists

Numbers convert to each other and every type converts to `TEXT`; whether the values fit is not
known.

```sql migration
SET lock_timeout = '1s';
-- error: [table-rewrite] "while changing `total` to INTEGER rewrites it"
ALTER TABLE orders ALTER COLUMN total TYPE INTEGER;
-- error: [table-rewrite] "while changing `paid` to TEXT rewrites it"
ALTER TABLE orders ALTER COLUMN paid TYPE TEXT;
-- error: [table-rewrite] "while changing `mood` to TEXT rewrites it"
ALTER TABLE orders ALTER COLUMN mood TYPE TEXT;
-- error: [table-rewrite] "while changing `note` to INTEGER rewrites it"
ALTER TABLE orders ALTER COLUMN note TYPE INTEGER USING note::integer;
```

## An enum has no cast to another enum

```sql migration
SET lock_timeout = '1s';
CREATE TYPE feeling AS ENUM ('ok', 'sad');
-- error: [rejected-migration] "PostgreSQL refuses to change `mood` of `orders` from mood to feeling: no cast does it automatically; add `USING mood::TEXT::feeling`"
-- error: [table-rewrite] "while changing `mood` to feeling rewrites it"
ALTER TABLE orders ALTER COLUMN mood TYPE feeling;
```

## Replacing an enum

A renamed enum is still the column's type; the new one of the old name is another.

```sql migration
SET lock_timeout = '1s';
ALTER TYPE mood RENAME TO mood_old;
ALTER TABLE orders ALTER COLUMN mood TYPE mood_old;
CREATE TYPE mood AS ENUM ('ok', 'sad', 'calm');
-- error: [rejected-migration] "add `USING mood::TEXT::mood`"
-- error: [table-rewrite] "while changing `mood` to mood rewrites it"
ALTER TABLE orders ALTER COLUMN mood TYPE mood;
```

An array of it follows the rename too.

```sql migration
CREATE TABLE days (moods mood[]);
ALTER TYPE mood RENAME TO mood_old;
CREATE TYPE mood AS ENUM ('ok', 'sad', 'calm');
-- error: [rejected-migration] "PostgreSQL refuses to change `moods` of `days` from mood_old[] to mood[]: no cast does it automatically; add `USING moods::TEXT::mood[]`"
ALTER TABLE days ALTER COLUMN moods TYPE mood[];
```

## A type SQLTy does not judge

A domain and an extension's type are left alone, even where PostgreSQL refuses, as here.

```sql migration
SET lock_timeout = '1s';
CREATE DOMAIN quantity AS INTEGER;
-- error: [table-rewrite] "while changing `note` to quantity rewrites it"
ALTER TABLE orders ALTER COLUMN note TYPE quantity;
```

## A cast the migrations create

```sql migration
SET lock_timeout = '1s';
CREATE CAST (text AS boolean) WITH INOUT AS ASSIGNMENT;
-- error: [table-rewrite] "while changing `note` to BOOLEAN rewrites it"
ALTER TABLE orders ALTER COLUMN note TYPE BOOLEAN;
```

## A table the migration creates

PostgreSQL refuses these on an empty table too.

```sql migration
CREATE TABLE fresh (a TEXT, b TEXT);
CREATE VIEW fresh_a AS SELECT a FROM fresh;
-- error: [rejected-migration] "PostgreSQL refuses to drop `a` of `fresh`: view `fresh_a` reads it"
ALTER TABLE fresh DROP COLUMN a;
-- error: [rejected-migration] "PostgreSQL refuses to change `b` of `fresh` from TEXT to INTEGER"
ALTER TABLE fresh ALTER COLUMN b TYPE INTEGER;
```

## What SQLTy cannot tell is not reported

`missing_table` is in no migration, so `note` may belong to it; a whole-row reference reads no
single column.

```sql migration
SET lock_timeout = '1s';
-- error:
CREATE VIEW guessed AS SELECT note FROM orders JOIN missing_table ON true;
ALTER TABLE orders DROP COLUMN note;
CREATE VIEW whole AS SELECT o FROM orders o;
ALTER TABLE orders DROP COLUMN paid;
```
