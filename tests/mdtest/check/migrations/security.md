# Security

The `security` group reports grants, roles, functions, constraints and policies that weaken access control.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT, team_id BIGINT);
```

## Security

### Every rule of the group at once

```toml
[tool.sqlty.rules]
security = "warn"
```

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT NOT NULL);
GRANT SELECT ON users TO PUBLIC;
```

```sql migration
SET lock_timeout = '1s';
GRANT SELECT ON users TO PUBLIC;
-- error: [broad-grant] "`GRANT ALL` also gives `TRUNCATE`, `REFERENCES` and `TRIGGER`: grant only the privileges the role uses, such as `SELECT, INSERT, UPDATE`"
GRANT ALL PRIVILEGES ON ALL TABLES IN SCHEMA public TO app;
GRANT SELECT ON users TO app;
-- error: [privileged-role] "gives the role `CREATEROLE`, `REPLICATION`, which skip privileges or row-level security that guard the data: grant an application role only what it uses"
-- error: [role-password] "a password in a schema file is in the repository and every copy of it: set it outside the migrations, with `\password` or from a secret store"
CREATE USER ops CREATEROLE REPLICATION ENCRYPTED PASSWORD 'SCRAM-SHA-256$4096:abc';
CREATE ROLE app NOSUPERUSER PASSWORD NULL;
ALTER ROLE app NOBYPASSRLS;
-- error: [role-password] "a password in a schema file is in the repository and every copy of it: set it outside the migrations, with `\password` or from a secret store"
ALTER USER app WITH PASSWORD 'x';
CREATE FUNCTION f() RETURNS int LANGUAGE sql SECURITY INVOKER AS $$ SELECT 1 $$;
CREATE FUNCTION g() RETURNS int LANGUAGE sql SECURITY DEFINER SET SEARCH_PATH TO pg_catalog AS $$ SELECT 1 $$;
-- error: [constant-check] "`CHECK (1 = 1)` is true or null for every row, so it rejects nothing: drop the part that always holds"
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while the constraint checks every row of `users`: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it"
ALTER TABLE users ADD CONSTRAINT always CHECK (1 = 1);
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while the constraint checks every row of `users`: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it"
ALTER TABLE users ADD CONSTRAINT nonempty CHECK (email = email);
-- error: [constraint-scan] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes while the constraint checks every row of `users`: add it `NOT VALID`, then `VALIDATE CONSTRAINT` it"
ALTER TABLE users ADD CONSTRAINT email_set CHECK ((email <> '') OR (id < 0));
```

## Row-level security policies

```toml
[tool.sqlty.rules]
security = "warn"
```

```sql schema
CREATE TABLE posts (id BIGINT PRIMARY KEY, author TEXT NOT NULL);
ALTER TABLE posts ENABLE ROW LEVEL SECURITY;
-- error: [permissive-policy] "policy `anyone_writes` on `posts` has `WITH CHECK` true for every row, so it lets every role it applies to through: compare a column with the session, or drop the policy"
CREATE POLICY anyone_writes ON posts FOR INSERT WITH CHECK (1 = 1 OR author = current_user);
CREATE POLICY gate ON posts AS RESTRICTIVE USING (true);
CREATE POLICY readers ON posts FOR SELECT USING (author = current_user);
-- error: [permissive-policy] "policy `readers` on `posts` has `USING` true for every row, so it lets every role it applies to through: compare a column with the session, or drop the policy"
ALTER POLICY readers ON posts USING (author = current_user OR true);
CREATE POLICY nulls ON posts USING (NULL = NULL);
-- error: [user-editable-policy] "policy `meta` on `posts` reads `user_metadata` from the JWT, which the user can change: read `app_metadata` or a table the user cannot write"
CREATE POLICY meta ON posts USING (author = (auth.jwt() -> 'user_metadata' ->> 'name'));
CREATE POLICY app ON posts USING (author = (auth.jwt() -> 'app_metadata' ->> 'name'));
-- error: [user-editable-policy] "policy `raw` on `posts` reads `user_metadata` from the JWT, which the user can change: read `app_metadata` or a table the user cannot write"
CREATE POLICY raw ON posts USING (author = (SELECT u.raw_user_meta_data ->> 'name' FROM auth.users AS u WHERE u.id = auth.uid()));
```
