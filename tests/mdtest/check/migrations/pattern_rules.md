# Pattern rules

The statements at the edge of what the rules written as patterns match (`r[diagnostics.rules.patterns.match]`).

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT);
```

## Statement patterns

```toml
[tool.sqlty.rules]
security = "warn"
schema-style = "warn"
```

### Names, comments and case

```sql migration
-- error: [security-definer-search-path] "procedure `app.purge` runs `SECURITY DEFINER` with the caller's `search_path`, so a caller who can create objects in a schema on it runs their own code as the owner: add `SET search_path = pg_catalog, pg_temp`"
create /* note */ or replace procedure app.purge() language sql security /* note */ definer as $$ SELECT 1 $$;
-- error: [drop-schema-or-database] "`DROP SCHEMA` deletes everything in it at once: run it as a separate, reviewed step, not in a migration"
drop schema if exists app cascade;
```

### Words inside a string or a quoted name are not keywords

```sql migration
-- error:
CREATE FUNCTION f() RETURNS text LANGUAGE sql AS $$ SELECT 'security definer' $$;
CREATE DOMAIN "check" AS TEXT;
CREATE ROLE "superuser" NOLOGIN;
```

### A user mapping is not a role

```sql migration
-- error:
CREATE USER MAPPING FOR app SERVER files OPTIONS (user 'app', password 'x');
```

## Clause patterns

```toml
[tool.sqlty.rules]
security = "warn"
```

### One finding per grant, the first pattern winning

```sql migration
-- error: [broad-grant] "grants to `PUBLIC`, every role of the cluster, present and future: grant to the role that needs it"
GRANT ALL ON users TO app, PUBLIC;
-- error: [broad-grant] "`GRANT ALL` gives every privilege of the object, present and future: grant only the privileges the role uses"
GRANT ALL ON SCHEMA public TO app, "public";
```

### A check in a new column

```toml
[tool.sqlty.rules]
constant-check = "warn"
constraint-scan = "ignore"
```

```sql migration
SET lock_timeout = '1s';
-- error: [constant-check] "`CHECK (true)` is true or null for every row, so it rejects nothing: drop the part that always holds"
ALTER TABLE users ADD COLUMN a INT CHECK (true), ADD COLUMN b INT CHECK (b > 0);
```

## Column patterns

```toml
[tool.sqlty.rules]
schema-style = "warn"
```

### A key that is also an identity is reported as a key

```sql migration
-- error: [prefer-identity] "key `id` is `int`, which runs out at 2147483647: declare it `BIGINT GENERATED ALWAYS AS IDENTITY` (PostgreSQL 10 or later)"
CREATE TABLE teams (id INT GENERATED ALWAYS AS IDENTITY PRIMARY KEY);
```

### A length pattern needs the length, an array is judged by its element

```sql migration
-- error: [prefer-text] "`tags` is `varchar(20)[]`: raising the limit later changes the column type; declare it `TEXT` with a `CHECK (char_length(tags) <= n)`"
CREATE TABLE notes (title VARCHAR, tags VARCHAR(20)[]);
```

### A column named like its type

```sql migration
-- error: [prefer-timestamptz] "`timestamp` is `timestamp`, a time without its zone that each session reads in its own: declare it `TIMESTAMPTZ`"
-- error: [prefer-text] "`character` is `character varying(20)`: raising the limit later changes the column type; declare it `TEXT` with a `CHECK (char_length(character) <= n)`"
CREATE TABLE marks (timestamp timestamp, "character" character varying(20));
```

### An array is no key, a type is found behind its schema

```sql migration
CREATE TABLE sets (ids INT[] PRIMARY KEY, more SERIAL[]);
-- error: [prefer-identity] "key `id` is `int4`, which runs out at 2147483647: declare it `BIGINT GENERATED ALWAYS AS IDENTITY` (PostgreSQL 10 or later)"
CREATE TABLE parts (id pg_catalog.int4 PRIMARY KEY);
```
