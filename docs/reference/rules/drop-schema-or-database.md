---
order: 464
group: "schema-style"
severity: "ignore"
fixable: false
summary: "Migration drops a schema or a database"
origin: "Migration"
---

# drop-schema-or-database

Default severity: **ignore**

## What it does

Reports a new `DROP SCHEMA` or `DROP DATABASE`.

```toml
[tool.sqlty.rules]
drop-schema-or-database = "warn"
```

```sql migration
-- error: [drop-schema-or-database] "`DROP SCHEMA` deletes everything in it at once: run it as a separate, reviewed step, not in a migration"
DROP SCHEMA reporting CASCADE;
```

<!-- generated:patterns -->
## What it matches

- `DROP <kind> ...`
    - `<kind>` is `SCHEMA` or `DATABASE`

<!-- /generated:patterns -->

## Why is this bad?

Either statement deletes every table, and every row, in it at once. In a
migration it runs on every environment the migration reaches, after a review that
was reading for schema changes.

## How to fix

Leave it out of the migrations, and run it by hand as a reviewed step once nothing
uses the schema.

## Configuration

Off by default: it reports a house style, not SQL that fails or blocks, so a
team turns it on alone, or with every [schema style](../../migration-safety.md#house-style) rule:

```toml
[tool.sqlty.rules]
schema-style = "warn"
drop-schema-or-database = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing tables are never reported. `-- sqlty: ignore[drop-schema-or-database]` on the first line of a statement, or alone on its line above the statement, drops it.
