---
order: 466
group: "security"
severity: "ignore"
fixable: false
summary: "Migration grants to PUBLIC or grants ALL privileges"
origin: "Migration"
---

# broad-grant

Default severity: **ignore**

## What it does

Reports a new `GRANT` to `PUBLIC`, and a new `GRANT ALL` to any role.
[CWE-732](https://cwe.mitre.org/data/definitions/732.html): incorrect permission
assignment for a critical resource.

```toml
[tool.sqlty.rules]
broad-grant = "warn"
```

```sql migration
-- error: [broad-grant] "grants to `PUBLIC`, every role of the cluster, present and future: grant to the role that needs it"
GRANT SELECT ON users TO PUBLIC;
-- error: [broad-grant] "`GRANT ALL` also gives `TRUNCATE`, `REFERENCES` and `TRIGGER`: grant only the privileges the role uses, such as `SELECT, INSERT, UPDATE`"
GRANT ALL ON users TO app;
```

<!-- generated:patterns -->
## What it matches

Of those that fit the same part of the SQL, the first is reported:

- `GRANT <privileges> ON TABLE <objects> TO PUBLIC`, `GRANT <privileges> ON ALL TABLES IN SCHEMA <objects> TO PUBLIC` or `GRANT <privileges> ON <objects> TO PUBLIC`
- `GRANT ALL ON TABLE <objects> TO <roles>` or `GRANT ALL ON ALL TABLES IN SCHEMA <objects> TO <roles>`
- `GRANT ALL ON <objects> TO <roles>`

<!-- /generated:patterns -->

## Why is this bad?

`PUBLIC` is every role of the cluster, including the ones created later.
`ALL` also gives `TRUNCATE`, which empties the table, `REFERENCES` and `TRIGGER`,
which the application never needs.

## How to fix

Grant the privileges the role uses, to that role:

```toml
[tool.sqlty.rules]
broad-grant = "warn"
```

```sql migration
-- error:
GRANT SELECT, INSERT, UPDATE ON users TO app;
```

## Configuration

Off by default: whether a schema may grant, create roles or define functions this way
depends on how the team deploys, so a team turns it on alone, or with every
[security](../../migration-safety.md#security) rule:

```toml
[tool.sqlty.rules]
security = "warn"
broad-grant = "ignore"
```

Judged by [`sqlty breaking`](../../guide/breaking-changes.md#migrations-that-lock-tables)
in the `postgres` dialect, on the statements of the
[schema](../../guide/schema-inference.md) files that the `--against` baseline does
not have, so existing statements are never reported. `-- sqlty: ignore[broad-grant]` on the first line of a statement, or alone on its line above the statement, drops it.
