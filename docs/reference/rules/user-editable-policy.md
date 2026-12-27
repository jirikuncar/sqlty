---
order: 475
group: "security"
severity: "ignore"
fixable: false
summary: "Row-level security policy trusts `user_metadata` from the JWT"
origin: "Schema"
---

# user-editable-policy

Default severity: **ignore**

## What it does

Reports a `CREATE POLICY` or `ALTER POLICY` that reads `user_metadata`, as Supabase's
`auth.jwt() -> 'user_metadata'` does, or the `raw_user_meta_data` column it is stored in.
[CWE-639](https://cwe.mitre.org/data/definitions/639.html): authorization bypass
through user-controlled key.

```toml
[tool.sqlty.rules]
user-editable-policy = "warn"
```

```sql schema
CREATE TABLE projects (id BIGINT PRIMARY KEY, org_id TEXT NOT NULL);
ALTER TABLE projects ENABLE ROW LEVEL SECURITY;
-- error: [user-editable-policy] "policy `by_org` on `projects` reads `user_metadata` from the JWT, which the user can change: read `app_metadata` or a table the user cannot write"
CREATE POLICY by_org ON projects USING (org_id = current_setting('request.jwt.claims')::jsonb -> 'user_metadata' ->> 'org_id');
```

<!-- generated:patterns -->
## What it matches

- a policy `<policy> ON <table> ...`
    - `...` contains `user_metadata`, `'user_metadata'`, `raw_user_meta_data` or `'raw_user_meta_data'`

<!-- /generated:patterns -->

## Why is this bad?

A signed-in user can change their own `user_metadata`, so a policy that reads it lets
them pick whose rows they see: setting `org_id` to another organization's opens its
projects.

## How to fix

Read `app_metadata`, which only the server can write, or a membership table the user
cannot write:

```toml
[tool.sqlty.rules]
user-editable-policy = "warn"
```

```sql schema
CREATE TABLE projects (id BIGINT PRIMARY KEY, org_id TEXT NOT NULL);
ALTER TABLE projects ENABLE ROW LEVEL SECURITY;
-- error:
CREATE POLICY by_org ON projects USING (org_id = current_setting('request.jwt.claims')::jsonb -> 'app_metadata' ->> 'org_id');
```

## Configuration

Off by default, as a project without Supabase-style JWTs has no `user_metadata` to
trust. Turn it on alone, or with every [security](../../migration-safety.md#security) rule:

```toml
[tool.sqlty.rules]
security = "warn"
user-editable-policy = "ignore"
```

Judged by `sqlty check` on the PostgreSQL [schema](../../guide/schema-inference.md),
on the statement that creates or last alters the policy, as
[`tenant-policy`](tenant-policy.md) is; it shares that rule's reading of policies.
`-- sqlty: ignore[user-editable-policy]` on the first line of the statement, or alone on its line above it, drops it.
