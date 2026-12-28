---
order: 459
group: "migration"
severity: "error"
fixable: false
summary: "Migration statement PostgreSQL refuses"
origin: "Migration"
---

# rejected-migration

Default severity: **error**

## What it does

Reports a new statement PostgreSQL refuses, whatever rows the tables hold: dropping a table, view
or column that a view reads or a foreign key references without `CASCADE`, changing the type of a
column that a view reads, and changing a column to a type its own does not convert to without
`USING`.

`against.sql`:

```sql
CREATE TABLE orders (id BIGINT PRIMARY KEY, legacy_ref TEXT, note TEXT, code VARCHAR(50));
CREATE VIEW order_refs AS SELECT id, legacy_ref, code FROM orders;
```

```sql migration
SET lock_timeout = '2s';
-- error: [rejected-migration] "PostgreSQL refuses to drop `legacy_ref` of `orders`: view `order_refs` reads it; drop or replace the view first, or add `CASCADE` to drop it too"
ALTER TABLE orders DROP COLUMN legacy_ref;
-- error: [rejected-migration] "PostgreSQL refuses to change the type of `code` of `orders`: view `order_refs` reads it; drop the view first and create it again after"
ALTER TABLE orders ALTER COLUMN code TYPE TEXT;
-- error: [rejected-migration] "PostgreSQL refuses to change `note` of `orders` from TEXT to INTEGER: no cast does it automatically; add `USING note::INTEGER`"
-- error: [table-rewrite] "while changing `note` to INTEGER rewrites it"
ALTER TABLE orders ALTER COLUMN note TYPE INTEGER;
```

## Why is this bad?

The migration stops with `cannot drop column legacy_ref of table orders because other objects
depend on it`, `cannot alter type of a column used by a view or rule` or `column "note" cannot be
cast automatically to type integer`, and the deploy with it. In a file that does not run in one
transaction, the statements before it stay applied.

## How to fix

Drop the view first and create it again without the column, in one transaction:

```sql migration
BEGIN;
SET LOCAL lock_timeout = '2s';
-- error:
DROP VIEW order_refs;
ALTER TABLE orders DROP COLUMN legacy_ref;
CREATE VIEW order_refs AS SELECT id, code FROM orders;
COMMIT;
```

`CASCADE` drops the view and does not bring it back; `sqlty breaking` then reports each query that
still reads it as [`unknown-table`](unknown-table.md). For a type change, write the conversion:
`USING note::integer`.

## Configuration

```toml
[tool.sqlty.rules]
rejected-migration = "warn"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of `migrations` that the `--against` baseline does
not have. Only views and foreign keys the migrations create are known; a partition, an
inheritance child, a generated column, a policy, a trigger or a function that uses the column is not judged, nor is a `DEFAULT` that does
not convert to the new type. `-- sqlty: ignore[rejected-migration]` on the first line of a statement, or alone on its line above the statement, drops it.
