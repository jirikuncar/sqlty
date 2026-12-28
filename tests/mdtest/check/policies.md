# Lint: row-level security policies

`permissive-policy` and `user-editable-policy` judge the policies the schema is left with.

```toml
[tool.sqlty.rules]
permissive-policy = "warn"
user-editable-policy = "warn"
tenant-policy = "ignore"
```

## The first clause that holds is named, once per policy

```sql schema
CREATE TABLE notes (id BIGINT PRIMARY KEY, owner TEXT NOT NULL);
ALTER TABLE notes ENABLE ROW LEVEL SECURITY;
-- error: [permissive-policy] "policy `Any` on `notes` has `USING` true for every row"
CREATE POLICY "Any" ON notes USING (owner = 'a' OR 1 = 1) WITH CHECK (true);
-- error: [permissive-policy] "policy `add` on `notes` has `WITH CHECK` true for every row"
CREATE POLICY add ON notes FOR INSERT WITH CHECK (true);
-- error:
CREATE POLICY narrow ON notes AS RESTRICTIVE USING (true);
CREATE POLICY none ON notes USING (NULL);
```

## User metadata at any depth of a clause

```sql schema
CREATE TABLE notes (id BIGINT PRIMARY KEY, owner TEXT NOT NULL);
ALTER TABLE notes ENABLE ROW LEVEL SECURITY;
-- error: [user-editable-policy] "policy `own` on `notes` reads `user_metadata` from the JWT"
CREATE POLICY own ON notes USING (owner = (auth.jwt() -> 'user_metadata' ->> 'name'));
-- error:
CREATE POLICY app ON notes USING (owner = (auth.jwt() -> 'app_metadata' ->> 'name'));
CREATE POLICY said ON notes USING (owner <> 'the user_metadata of a user');
```

## Each clause of a policy

A policy is reported once per rule, for the first clause that fits. A restrictive one only narrows what others allow, so letting every row through is no risk, but trusting `user_metadata` is.

```toml
[tool.sqlty.rules]
permissive-policy = "warn"
user-editable-policy = "warn"
```

```sql schema
CREATE TABLE notes (id BIGINT PRIMARY KEY, owner TEXT);
-- error: [permissive-policy] "policy `both` on `notes` has `USING` true for every row"
CREATE POLICY both ON notes USING (true) WITH CHECK (1 = 1);
-- error: [permissive-policy] "policy `written` on `notes` has `WITH CHECK` true for every row"
CREATE POLICY written ON notes USING (owner = current_user) WITH CHECK (true);
-- error: [permissive-policy] "policy `mixed` on `notes` has `USING` true for every row"
-- error: [user-editable-policy] "policy `mixed` on `notes` reads `user_metadata` from the JWT"
CREATE POLICY mixed ON notes USING (true) WITH CHECK (owner = auth.jwt() -> 'user_metadata' ->> 'name');
-- error: [user-editable-policy] "policy `gate` on `notes` reads `user_metadata` from the JWT"
CREATE POLICY gate ON notes AS RESTRICTIVE USING (true) WITH CHECK (owner = USER_METADATA);
-- error:
CREATE POLICY cased ON notes USING (owner = auth.jwt() -> 'User_Metadata' ->> 'name');
```
