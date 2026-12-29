---
order: 474
group: "security"
severity: "ignore"
fixable: false
summary: "Row-level security policy lets every row through"
origin: "Schema"
---

# permissive-policy

Default severity: **ignore**

## What it does

Reports a permissive `CREATE POLICY` or `ALTER POLICY` whose `USING` or `WITH CHECK` is
true for every row: `true`, `1 = 1`, or an `OR` with such a branch.
[CWE-284](https://cwe.mitre.org/data/definitions/284.html): improper access control.

```toml
[tool.sqlty.rules]
permissive-policy = "warn"
```

```sql schema
CREATE TABLE notes (id BIGINT PRIMARY KEY, owner_id BIGINT NOT NULL, body TEXT);
ALTER TABLE notes ENABLE ROW LEVEL SECURITY;
-- error: [permissive-policy] "policy `read_all` on `notes` has `USING` true for every row, so it lets every role it applies to through: compare a column with the session, or drop the policy"
CREATE POLICY read_all ON notes USING (true);
```

<!-- generated:patterns -->
## What it matches

Of those that fit the same part of the SQL, the first is reported:

- a policy `<policy> ON <table> USING (<expr>) ...`
    - the policy is not `RESTRICTIVE`
    - `<expr>` is an expression that is true for every row
- a policy `<policy> ON <table> WITH CHECK (<expr>) ...`
    - the policy is not `RESTRICTIVE`
    - `<expr>` is an expression that is true for every row

<!-- /generated:patterns -->

## Why is this bad?

Permissive policies are combined with `OR`: one that is always true opens the table to
every role it applies to, whatever the other policies check. It is often a placeholder
left from setting up row-level security.

## How to fix

Compare a column with the session, so each role sees its own rows:

```toml
[tool.sqlty.rules]
permissive-policy = "warn"
```

```sql schema
CREATE TABLE notes (id BIGINT PRIMARY KEY, owner_id BIGINT NOT NULL, body TEXT);
-- error: [tenant-policy] "`notes` has row-level security without `FORCE ROW LEVEL SECURITY`, so its owner sees every tenant"
ALTER TABLE notes ENABLE ROW LEVEL SECURITY;
CREATE POLICY read_own ON notes USING (owner_id = current_setting('app.user_id')::bigint);
```

## Configuration

Off by default, as a policy that admits everyone can be meant, for a table of public
data. Turn it on alone, or with every [security](../../migration-safety.md#security) rule:

```toml
[tool.sqlty.rules]
security = "warn"
permissive-policy = "ignore"
```

Judged by `sqlty check` on the PostgreSQL [schema](../../guide/schema-inference.md),
on the statement that creates or last alters the policy, as
[`tenant-policy`](tenant-policy.md) is; it shares that rule's reading of policies.
`-- sqlty: ignore[permissive-policy]` on the first line of the statement, or alone on its line above it, drops it.
