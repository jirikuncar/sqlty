---
order: 463
group: "schema-style"
severity: "ignore"
fixable: false
summary: "Migration creates a domain with a CHECK constraint"
origin: "Migration"
---

# domain-check

Default severity: **ignore**

## What it does

Reports a new `CREATE DOMAIN` with a `CHECK` constraint.

```toml
[tool.sqlty.rules]
domain-check = "warn"
```

```sql migration
-- error: [domain-check] "changing the `CHECK` of a domain checks every column of every table that uses it: put the `CHECK` on the table"
CREATE DOMAIN email AS TEXT CHECK (VALUE LIKE '%@%');
```

<!-- generated:patterns -->
## What it matches

- `CREATE DOMAIN ...`
    - `...` contains `CHECK`

<!-- /generated:patterns -->

## Why is this bad?

Adding or changing a domain's constraint checks every column of every table that
uses the domain, under a lock, and cannot be added `NOT VALID` per table.

## How to fix

Use the base type and put the `CHECK` on each table, where it can be added
`NOT VALID` and validated later:

```toml
[tool.sqlty.rules]
domain-check = "warn"
```

```sql migration
-- error:
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT NOT NULL CHECK (email LIKE '%@%'));
```

## Configuration

Off by default: it reports a house style, not SQL that fails or blocks, so a
team turns it on alone, or with every [schema style](../../migration-safety.md#house-style) rule:

```toml
[tool.sqlty.rules]
schema-style = "warn"
domain-check = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing tables are never reported. `-- sqlty: ignore[domain-check]` on the first line of a statement, or alone on its line above the statement, drops it.
