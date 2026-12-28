---
order: 467
group: "security"
severity: "ignore"
fixable: false
summary: "Migration gives a role SUPERUSER, BYPASSRLS, CREATEROLE or REPLICATION"
origin: "Migration"
---

# privileged-role

Default severity: **ignore**

## What it does

Reports a new `CREATE ROLE`, `CREATE USER` or `ALTER ROLE` that gives the role
`SUPERUSER`, `BYPASSRLS`, `CREATEROLE` or `REPLICATION`.
[CWE-250](https://cwe.mitre.org/data/definitions/250.html): execution with
unnecessary privileges.

```toml
[tool.sqlty.rules]
privileged-role = "warn"
```

```sql migration
-- error: [privileged-role] "gives the role `SUPERUSER`, skipping privileges or row-level security that guard the data: grant an application role only what it uses"
CREATE ROLE admin SUPERUSER;
-- error: [privileged-role] "gives the role `BYPASSRLS`, skipping privileges or row-level security that guard the data: grant an application role only what it uses"
ALTER ROLE app BYPASSRLS;
```

<!-- generated:patterns -->
## What it matches

- `CREATE <kind> <role> ...` or `ALTER <kind> <role> ...`
    - `<kind>` is `ROLE`, `USER` or `GROUP`
    - `...` contains `SUPERUSER`, `BYPASSRLS`, `CREATEROLE` or `REPLICATION`
    - `...` does not contain `FOR`

<!-- /generated:patterns -->

## Why is this bad?

A superuser skips every privilege check and can read files and run programs on the
server. `BYPASSRLS` skips row-level security, `CREATEROLE` can create roles with
more access than its own, and `REPLICATION` can stream every row of the database.

## How to fix

Create the application role without them, and grant it the privileges its queries
use:

```toml
[tool.sqlty.rules]
privileged-role = "warn"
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
privileged-role = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing statements are never reported. `-- sqlty: ignore[privileged-role]` on the first line of a statement, or alone on its line above the statement, drops it.
