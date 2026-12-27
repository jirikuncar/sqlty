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
-- error: [rejected-migration] "PostgreSQL refuses to drop `legacy_ref` of `orders`: view `order_refs` reads it; drop or replace the view first, or add `CASCADE` to drop it too"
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
-- error: [rejected-migration] "PostgreSQL refuses to drop `id` of `orders`: foreign key `orders_parent` of `orders` references it, and 1 more object depends on it"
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
-- error: [rejected-migration] "PostgreSQL refuses to drop `orders`: view `order_refs` reads it"
DROP TABLE IF EXISTS orders RESTRICT;
-- error: [rejected-migration] "PostgreSQL refuses to drop `order_refs`: view `ref_ids` reads it"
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

## Changing the type of a column a view reads

`cannot alter type of a column used by a view or rule`, even for a change that rewrites nothing
and with `USING`.

```sql migration
SET lock_timeout = '1s';
-- error: [rejected-migration] "PostgreSQL refuses to change the type of `code` of `orders`: view `order_refs` reads it; drop the view first and create it again after"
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
-- error: [rejected-migration] "PostgreSQL refuses to change `mood` of `orders` from mood to feeling"
-- error: [table-rewrite] "while changing `mood` to feeling rewrites it"
ALTER TABLE orders ALTER COLUMN mood TYPE feeling;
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
