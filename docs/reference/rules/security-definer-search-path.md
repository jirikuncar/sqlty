---
order: 468
group: "security"
severity: "ignore"
fixable: false
summary: "SECURITY DEFINER function does not set its `search_path`"
origin: "Migration"
---

# security-definer-search-path

Default severity: **ignore**

## What it does

Reports a new `CREATE FUNCTION` or `CREATE PROCEDURE` that is `SECURITY DEFINER`
without a `SET search_path`.
[CWE-426](https://cwe.mitre.org/data/definitions/426.html): untrusted search path.

```toml
[tool.sqlty.rules]
security-definer-search-path = "warn"
```

```sql migration
-- error: [security-definer-search-path] "function `user_count` runs `SECURITY DEFINER` with the caller's `search_path`, so a caller who can create objects in a schema on it runs their own code as the owner: add `SET search_path = pg_catalog, pg_temp`"
CREATE FUNCTION user_count() RETURNS bigint LANGUAGE sql SECURITY DEFINER AS $$ SELECT count(*) FROM users $$;
```

<!-- generated:patterns -->
## What it matches

- `CREATE <kind> <name> ...` or `CREATE OR REPLACE <kind> <name> ...`
    - `<kind>` is `FUNCTION` or `PROCEDURE`
    - `...` contains `SECURITY DEFINER`
    - `...` does not contain `SET search_path`

<!-- /generated:patterns -->

## Why is this bad?

The function runs with its owner's privileges but resolves names on the caller's
`search_path`. A caller who can create objects in a schema on that path, such as
`pg_temp`, puts a table or function there that the body then uses as the owner.

## How to fix

Fix the path in the function, with `pg_temp` last, and qualify what the body uses:

```toml
[tool.sqlty.rules]
security-definer-search-path = "warn"
```

```sql migration
-- error:
CREATE FUNCTION user_count() RETURNS bigint LANGUAGE sql SECURITY DEFINER SET search_path = pg_catalog, pg_temp AS $$ SELECT count(*) FROM public.users $$;
```

## Configuration

Off by default: whether a schema may grant, create roles or define functions this way
depends on how the team deploys, so a team turns it on alone, or with every
[security](../../migration-safety.md#security) rule:

```toml
[tool.sqlty.rules]
security = "warn"
security-definer-search-path = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing statements are never reported. `-- sqlty: ignore[security-definer-search-path]` on the first line of a statement, or alone on its line above the statement, drops it.
