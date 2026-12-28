---
order: 461
group: "schema-style"
severity: "ignore"
fixable: false
summary: "Migration declares a `varchar` column with a length"
origin: "Migration"
---

# prefer-text

Default severity: **ignore**

## What it does

Reports a new column of type `varchar(n)` or `character varying(n)`, arrays
included.

```toml
[tool.sqlty.rules]
prefer-text = "warn"
```

```sql migration
-- error: [prefer-text] "`name` is `varchar(100)`: raising the limit later changes the column type; declare it `TEXT` with a `CHECK (char_length(name) <= n)`"
CREATE TABLE users (id BIGINT PRIMARY KEY, name VARCHAR(100) NOT NULL);
```

<!-- generated:patterns -->
## What it matches

- a column `<name> varchar(<n>)` or `<name> character varying(<n>)`

<!-- /generated:patterns -->

## Why is this bad?

The length is part of the type, so raising it later is an `ALTER COLUMN ... TYPE`,
and lowering it rewrites the table. `varchar(n)` is no faster than `text`.

## How to fix

Declare the column `TEXT` and check its length, a constraint that is dropped and
added again `NOT VALID` when the limit changes:

```toml
[tool.sqlty.rules]
prefer-text = "warn"
```

```sql migration
-- error:
CREATE TABLE users (id BIGINT PRIMARY KEY, name TEXT NOT NULL CHECK (char_length(name) <= 100));
```

## Configuration

Off by default: it reports a house style, not SQL that fails or blocks, so a
team turns it on alone, or with every [schema style](../../migration-safety.md#house-style) rule:

```toml
[tool.sqlty.rules]
schema-style = "warn"
prefer-text = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing tables are never reported. `-- sqlty: ignore[prefer-text]` on the first line of a statement, or alone on its line above the statement, drops it.
