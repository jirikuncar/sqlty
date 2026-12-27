---
order: 463
group: "schema-style"
severity: "ignore"
fixable: false
summary: "Migration declares a column of an OID alias type `pg_upgrade` refuses"
origin: "Migration"
---

# reg-type-column

Default severity: **ignore**

## What it does

Reports a new column of an OID alias type other than `regclass`, `regdatabase`, `regrole`
and `regtype`, arrays included.

```toml
[tool.sqlty.rules]
reg-type-column = "warn"
```

```sql migration
-- error: [reg-type-column] "`handler` is `regproc`, whose stored OIDs `pg_upgrade` cannot carry over, so it refuses the database: store an `oid` or the object's name"
CREATE TABLE hooks (id BIGINT PRIMARY KEY, handler REGPROC NOT NULL);
```

<!-- generated:patterns -->
## What it matches

- a column `<name> <type>`
    - `<type>` is `regcollation`, `regconfig`, `regdictionary`, `regnamespace`, `regoper`, `regoperator`, `regproc` or `regprocedure`

<!-- /generated:patterns -->

## Why is this bad?

The column stores object identifiers that a new cluster assigns differently, so `pg_upgrade`
refuses a database with such a column in a user table.

## How to fix

Store the object's name, or a plain `oid` resolved when it is read:

```toml
[tool.sqlty.rules]
reg-type-column = "warn"
```

```sql migration
-- error:
CREATE TABLE hooks (id BIGINT PRIMARY KEY, handler TEXT NOT NULL, db REGDATABASE);
```

## Configuration

Off by default: it reports a house style, not SQL that fails or blocks, so a
team turns it on alone, or with every [schema style](../../migration-safety.md#house-style) rule:

```toml
[tool.sqlty.rules]
schema-style = "warn"
reg-type-column = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing tables are never reported. `-- sqlty: ignore[reg-type-column]` on the first line of a statement, or alone on its line above the statement, drops it.
