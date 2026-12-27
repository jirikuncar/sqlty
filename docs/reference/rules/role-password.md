---
order: 467
group: "security"
severity: "ignore"
fixable: false
summary: "Migration sets a role password in a schema file"
origin: "Migration"
---

# role-password

Default severity: **ignore**

## What it does

Reports a new `CREATE ROLE`, `CREATE USER` or `ALTER ROLE` with a `PASSWORD`,
hashed or not; `PASSWORD NULL` is not reported.
[CWE-798](https://cwe.mitre.org/data/definitions/798.html): use of hard-coded
credentials.

```toml
[tool.sqlty.rules]
role-password = "warn"
```

```sql migration
-- error: [role-password] "a password in a schema file is in the repository and every copy of it: set it outside the migrations, with `\password` or from a secret store"
CREATE ROLE app LOGIN PASSWORD 'secret';
```

<!-- generated:patterns -->
## What it matches

- `CREATE <kind> <role> ...` or `ALTER <kind> <role> ...`
    - `<kind>` is `ROLE`, `USER` or `GROUP`
    - `...` contains `PASSWORD <value>`
    - `<value>` is not `NULL`
    - `...` does not contain `FOR`

<!-- /generated:patterns -->

## Why is this bad?

The password is in the repository, its history and every clone, and the same one
reaches every environment the migration runs on. A SCRAM hash can still be
guessed offline.

## How to fix

Create the role without a password and set it outside the migrations, with
`\password` in `psql` or from a secret store:

```toml
[tool.sqlty.rules]
role-password = "warn"
```

```sql migration
-- error:
CREATE ROLE app LOGIN;
```

## Configuration

Off by default: whether a schema may grant, create roles or define functions this way
depends on how the team deploys, so a team turns it on alone, or with every
[security](../../migration-safety.md#security) rule:

```toml
[tool.sqlty.rules]
security = "warn"
role-password = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing statements are never reported. `-- sqlty: ignore[role-password]` on the first line of a statement, or alone on its line above the statement, drops it.
