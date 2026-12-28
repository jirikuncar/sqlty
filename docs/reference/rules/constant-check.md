---
order: 470
group: "security"
severity: "ignore"
fixable: false
summary: "Migration adds a CHECK constraint that every row passes"
origin: "Migration"
---

# constant-check

Default severity: **ignore**

## What it does

Reports a new `CHECK` constraint, of a column or a table, that is true or null for every
row, which PostgreSQL accepts alike: `TRUE`, `NULL`, a comparison of two equal literals
such as `1 = 1` or of a literal with `NULL`, or an `OR` with such a branch.
[CWE-571](https://cwe.mitre.org/data/definitions/571.html): expression is always
true.

```toml
[tool.sqlty.rules]
constant-check = "warn"
```

```sql migration
-- error: [constant-check] "`CHECK (total > 0 OR true)` is true or null for every row, so it rejects nothing: drop the part that always holds"
CREATE TABLE orders (id BIGINT PRIMARY KEY, total NUMERIC CHECK (total > 0 OR TRUE));
```

<!-- generated:patterns -->
## What it matches

- `CHECK (<expr>)`
    - `<expr>` is an expression that is true or null for every row

<!-- /generated:patterns -->

## Why is this bad?

The constraint looks like a guarantee but rejects nothing, often because a debugging
`OR TRUE` was left in. Code and reviewers then trust values it never checked.

## How to fix

Drop the branch that is always true:

```toml
[tool.sqlty.rules]
constant-check = "warn"
```

```sql migration
-- error:
CREATE TABLE orders (id BIGINT PRIMARY KEY, total NUMERIC CHECK (total > 0));
```

## Configuration

Off by default: whether a schema may grant, create roles or define functions this way
depends on how the team deploys, so a team turns it on alone, or with every
[security](../../migration-safety.md#security) rule:

```toml
[tool.sqlty.rules]
security = "warn"
constant-check = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing statements are never reported. `-- sqlty: ignore[constant-check]` on the first line of a statement, or alone on its line above the statement, drops it.
