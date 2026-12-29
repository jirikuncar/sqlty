# Database versions

`version` names the server versions a database runs on. Syntax the oldest of them lacks is
`unsupported-syntax`, naming the version that adds it.

```toml
[tool.sqlty]
version = ">=16"
schema = "schema.sql"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, tags JSONB);
```

## Syntax newer than the oldest version

```python
# error[20:23]: [unsupported-syntax] "`IGNORE NULLS` needs PostgreSQL 19; this database allows >=16"
a = "--sql\nSELECT LAG(id, 1, 0) IGNORE NULLS OVER (ORDER BY id) AS x FROM users"
# error: [unsupported-syntax] "`RESPECT NULLS` needs PostgreSQL 19; this database allows >=16"
b = "--sql\nSELECT first_value(id) RESPECT NULLS OVER (ORDER BY id) AS x FROM users"
# error: [unsupported-syntax] "`JSON_TABLE` needs PostgreSQL 17; this database allows >=16"
c = "--sql\nSELECT jt.x FROM users, JSON_TABLE(tags, '$[*]' COLUMNS (x INT PATH '$.x')) AS jt"
# error: [unsupported-syntax] "`MERGE ... RETURNING` needs PostgreSQL 17; this database allows >=16"
d = "--sql\nMERGE INTO users u USING users s ON u.id = s.id WHEN MATCHED THEN UPDATE SET name = s.name RETURNING u.id"
# error: [unsupported-syntax] "`WHEN NOT MATCHED BY SOURCE` needs PostgreSQL 17; this database allows >=16"
e = "--sql\nMERGE INTO users u USING users s ON u.id = s.id WHEN NOT MATCHED BY SOURCE THEN DELETE"
# error:
f = "--sql\nMERGE INTO users u USING users s ON u.id = s.id WHEN MATCHED THEN DELETE"
# error: [unsupported-syntax] "`ON CONFLICT DO SELECT` needs PostgreSQL 19; this database allows >=16"
g = "--sql\nINSERT INTO users (id) VALUES (1) ON CONFLICT (id) DO SELECT RETURNING name"
# error: [unknown-function] "function `casefold` needs PostgreSQL 18; this database allows >=16"
# error: [unknown-function] "function `error_on_null` needs PostgreSQL 19; this database allows >=16"
# error: [unknown-function] "function `uuidv7` needs PostgreSQL 18; this database allows >=16"
h = "--sql\nSELECT uuidv7() AS u, casefold(name) AS c, error_on_null(name) AS n FROM users"
```

## `RETURNING old` and `new` before PostgreSQL 18

A target or `FROM` table named `old` or `new` is no row version, so it needs no version.

```python
# error[64:67]: [unsupported-syntax] "`RETURNING old` needs PostgreSQL 18; this database allows >=16"
# error[74:77]: [unsupported-syntax] "`RETURNING new` needs PostgreSQL 18; this database allows >=16"
a = "--sql\nUPDATE users SET name = 'x' WHERE id = 1 RETURNING old.name, new.name"
# error: [unsupported-syntax] "`RETURNING old` needs PostgreSQL 18; this database allows >=16"
b = "--sql\nDELETE FROM users WHERE id = 1 RETURNING old.*"
# error: [unsupported-syntax] "`RETURNING old` needs PostgreSQL 18; this database allows >=16"
e = "--sql\nWITH u AS (UPDATE users SET name = 'x' WHERE id = 1 RETURNING \"old\".name AS n) SELECT n FROM u"
# error:
c = "--sql\nUPDATE users AS old SET name = 'x' WHERE old.id = 1 RETURNING old.name"
# error:
f = "--sql\nUPDATE users SET name = 'x' FROM users AS old WHERE old.id = users.id RETURNING old.name"
# error:
d = "--sql\nUPDATE users SET name = 'x' WHERE id = 1 RETURNING users.name"
```

## Every allowed version has it

The oldest version is the highest lower bound; an upper bound does not change it.

```toml
[tool.sqlty]
version = ">=15, >=17.2, <19"
```

```python
# error:
d = "--sql\nMERGE INTO users u USING users s ON u.id = s.id WHEN MATCHED THEN UPDATE SET name = s.name RETURNING u.id"
# error: [unsupported-syntax] "`IGNORE NULLS` needs PostgreSQL 19; this database allows >=15,>=17.2,<19"
a = "--sql\nSELECT LAG(id) IGNORE NULLS OVER (ORDER BY id) AS x FROM users"
```

## Strict, exact and excluded versions

`>` and `==` are lower bounds too, and a later lower clause that is lower changes nothing.

```toml
[tool.sqlty]
version = "==17.0, >16, !=17.1, <=18"
```

```python
# error:
d = "--sql\nMERGE INTO users u USING users s ON u.id = s.id WHEN MATCHED THEN UPDATE SET name = s.name RETURNING u.id"
# error: [unsupported-syntax] "`IGNORE NULLS` needs PostgreSQL 19; this database allows ==17.0,>16,!=17.1,<=18"
a = "--sql\nSELECT LAG(id) IGNORE NULLS OVER (ORDER BY id) AS x FROM users"
```

### PostgreSQL 18

```toml
[tool.sqlty]
version = ">=18"
```

```python
# error:
a = "--sql\nUPDATE users SET name = 'x' WHERE id = 1 RETURNING old.name, new.name"
```

## No lower bound

Without a lower bound any version is allowed, so nothing is reported, as without `version`.

```toml
[tool.sqlty]
version = "<18"
```

```python
# error:
a = "--sql\nSELECT LAG(id) IGNORE NULLS OVER (ORDER BY id) AS x FROM users"
```

## `MERGE` before PostgreSQL 15

```toml
[tool.sqlty]
version = ">=14"
```

```python
# error: [unsupported-syntax] "`MERGE` needs PostgreSQL 15; this database allows >=14"
f = "--sql\nMERGE INTO users u USING users s ON u.id = s.id WHEN MATCHED THEN DELETE"
```

## Functions a later allowed version removed

A built-in that an allowed version no longer has is `unknown-function` naming the version
that removed it: PostgreSQL 15 dropped the exclusive backup functions, 17 the background
writer's checkpoint counters.

```toml
[tool.sqlty]
version = ">=14"
```

```python
# error[20:35]: [unknown-function] "function `pg_start_backup` was removed in PostgreSQL 15; this database allows >=14"
# error: [unknown-function] "function `pg_start_backup` is not known to sqlty"
a = "--sql\nSELECT pg_start_backup('x') AS l"
# error: [unknown-function] "function `pg_is_in_backup` was removed in PostgreSQL 15; this database allows >=14"
# error: [unknown-function] "function `pg_catalog.pg_is_in_backup` is not known to sqlty"
b = "--sql\nSELECT 1 AS x FROM users WHERE pg_catalog.pg_is_in_backup()"
# error: [unknown-function] "function `pg_stat_get_buf_written_backend` was removed in PostgreSQL 17; this database allows >=14"
# error: [unknown-function] "function `pg_stat_get_buf_written_backend` is not known to sqlty"
c = "--sql\nSELECT pg_stat_get_buf_written_backend() AS n"
```

### Every allowed version has it

An upper bound before the removal allows no version without it.

```toml
[tool.sqlty]
version = ">=14, <15"
```

```python
# error: [unknown-function] "function `pg_start_backup` is not known to sqlty"
a = "--sql\nSELECT pg_start_backup('x') AS l"
```

## Without a schema

```toml
[tool.sqlty]
schema = []
```

```python
# error: [unsupported-syntax] "`JSON_TABLE` needs PostgreSQL 17; this database allows >=16"
c = "--sql\nSELECT jt.x FROM t, JSON_TABLE(t.tags, '$[*]' COLUMNS (x INT PATH '$.x')) AS jt"
```

## Each database has its own versions

A database without `version` inherits the top-level one, unless it sets another `dialect`. A
query is checked with the versions of the database its marker names, against the syntax of
its engine: PostgreSQL's `IGNORE NULLS` is no SQLite gate.

```toml
[tool.sqlty.databases.new]
version = ">=17"

[tool.sqlty.databases.inherited]

[tool.sqlty.databases.local]
dialect = "sqlite"
version = ">=3.35"
```

```python
# error:
a = "--sql sqlty:db=new\nSELECT jt.x FROM users, JSON_TABLE(tags, '$[*]' COLUMNS (x INT PATH '$.x')) AS jt"
# error: [unsupported-syntax] "`JSON_TABLE` needs PostgreSQL 17; this database allows >=16"
b = "--sql sqlty:db=inherited\nSELECT jt.x FROM users, JSON_TABLE(tags, '$[*]' COLUMNS (x INT PATH '$.x')) AS jt"
# error: [unsupported-syntax] "`IGNORE NULLS` needs PostgreSQL 19; this database allows >=17"
c = "--sql sqlty:db=new\nSELECT LAG(1) IGNORE NULLS OVER () AS x"
# error:
d = "--sql sqlty:db=local\nSELECT LAG(1) IGNORE NULLS OVER () AS x"
```

## A database of another dialect

A version of one engine means nothing to another, so a database that sets its own `dialect`
inherits no `version`.

```toml
[tool.sqlty]
dialect = "sqlite"
version = ">=3.35"
schema = []

[tool.sqlty.databases.pg]
dialect = "postgres"
```

```python
# error:
a = "--sql sqlty:db=pg\nMERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE"
```

## Query files

A `.sql` file is checked with the versions of the database its header names.

```toml
[tool.sqlty.databases.new]
version = ">=17"
```

```sql
-- name: merged
-- error: [unsupported-syntax] "`MERGE ... RETURNING` needs PostgreSQL 17; this database allows >=16"
MERGE INTO users u USING users s ON u.id = s.id WHEN MATCHED THEN DELETE RETURNING u.id;
```

```sql
-- sqlty: db=new

-- name: merged
-- error:
MERGE INTO users u USING users s ON u.id = s.id WHEN MATCHED THEN DELETE RETURNING u.id;
```

## Functions newer than the oldest version

A built-in function the oldest allowed version lacks is `unknown-function`, naming the
version that adds it. A function the schema defines with the same name is not reported.

```toml
[tool.sqlty]
version = ">=14"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, tags JSONB);
CREATE FUNCTION any_value(anyelement) RETURNS anyelement LANGUAGE sql AS 'SELECT $1';
```

```python
# error[20:32]: [unknown-function] "function `regexp_count` needs PostgreSQL 15; this database allows >=14"
a = "--sql\nSELECT regexp_count(name, 'a') AS n FROM users"
# error: [unknown-function] "function `to_bin` needs PostgreSQL 17; this database allows >=14"
b = "--sql\nSELECT pg_catalog.to_bin(id) AS b FROM users"
# error: [unknown-function] "function `pg_input_error_info` needs PostgreSQL 16; this database allows >=14"
c = "--sql\nSELECT message FROM pg_input_error_info('x', 'integer')"
# error:
d = "--sql\nSELECT any_value(name) AS n FROM users"
```

### A database's own functions

A query a marker routes to a database is read against that database's functions.

```toml
[tool.sqlty.databases.legacy]
schema = "legacy.sql"
```

`legacy.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT);
CREATE FUNCTION regexp_count(text, text) RETURNS integer LANGUAGE sql AS 'SELECT 0';
```

```python
# error:
a = "--sql sqlty:db=legacy\nSELECT regexp_count(name, 'a') AS n FROM users"
# error: [unknown-function] "function `any_value` needs PostgreSQL 16; this database allows >=14"
b = "--sql sqlty:db=legacy\nSELECT any_value(name) AS n FROM users"
```

## SQLite

The SQLite a Python build links differs by platform, so a SQLite database names its versions
too. `RETURNING` needs 3.35; the `->` and `->>` operators and `unixepoch()` need 3.38,
`iif()` 3.32, `UPDATE ... FROM` 3.33, and `RIGHT` and `FULL` joins and `IS [NOT] DISTINCT FROM`
3.39.

```toml
[tool.sqlty]
dialect = "sqlite"
version = ">=3.31"
schema = "lite.sql"
```

`lite.sql`:

```sql
CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT NOT NULL, meta TEXT);
CREATE TABLE tags (note_id INTEGER, name TEXT);
```

```python
# error[61:69]: [unsupported-syntax] "`RETURNING` needs SQLite 3.35; this database allows >=3.31"
a = "--sql\nINSERT INTO notes (body) VALUES ('x') RETURNING id, body"
# error: [unsupported-syntax] "`RETURNING` needs SQLite 3.35; this database allows >=3.31"
b = "--sql\nUPDATE notes SET body = 'y' WHERE id = 1 RETURNING id"
# error: [unsupported-syntax] "`RETURNING` needs SQLite 3.35; this database allows >=3.31"
c = "--sql\nDELETE FROM notes WHERE id = 1 RETURNING id"
# error[20:34]: [unsupported-syntax] "`->>` needs SQLite 3.38; this database allows >=3.31"
d = "--sql\nSELECT meta ->> '$.a' AS a FROM notes"
# error: [unsupported-syntax] "`->` needs SQLite 3.38; this database allows >=3.31"
e = "--sql\nSELECT meta -> '$.a' AS a FROM notes"
# error[20:29]: [unknown-function] "function `unixepoch` needs SQLite 3.38; this database allows >=3.31"
f = "--sql\nSELECT unixepoch() AS t"
# error: [unknown-function] "function `iif` needs SQLite 3.32; this database allows >=3.31"
g = "--sql\nSELECT iif(id > 1, 'a', 'b') AS x FROM notes"
# error:
h = "--sql\nSELECT date('now') AS d"
# error[13:19]: [unsupported-syntax] "`UPDATE ... FROM` needs SQLite 3.33; this database allows >=3.31"
i = "--sql\nUPDATE notes SET body = tags.name FROM tags WHERE tags.note_id = notes.id"
# error: [unsupported-syntax] "`RIGHT JOIN` needs SQLite 3.39; this database allows >=3.31"
j = "--sql\nSELECT n.id AS id FROM tags AS t RIGHT JOIN notes AS n ON n.id = t.note_id"
# error: [unsupported-syntax] "`FULL JOIN` needs SQLite 3.39; this database allows >=3.31"
k = "--sql\nSELECT t.name AS name FROM notes AS n FULL OUTER JOIN tags AS t ON n.id = t.note_id"
# error: [unsupported-syntax] "`IS DISTINCT FROM` needs SQLite 3.39; this database allows >=3.31"
m = "--sql\nSELECT id FROM notes WHERE meta IS DISTINCT FROM body"
# error: [unsupported-syntax] "`IS NOT DISTINCT FROM` needs SQLite 3.39; this database allows >=3.31"
n = "--sql\nSELECT id FROM notes WHERE meta IS NOT DISTINCT FROM body"
# error: [unsupported-syntax] "`RIGHT JOIN` needs SQLite 3.39; this database allows >=3.31"
o = "--sql\nSELECT id FROM notes WHERE id IN (SELECT n.id FROM tags AS t RIGHT JOIN notes AS n ON n.id = t.note_id)"
# error:
p = "--sql\nSELECT n.id AS id FROM notes AS n LEFT JOIN tags AS t ON n.id = t.note_id"
```

### A newer SQLite

```toml
[tool.sqlty]
version = ">=3.39"
```

```python
# error:
a = "--sql\nINSERT INTO notes (body) VALUES ('x') RETURNING id"
# error:
d = "--sql\nSELECT meta ->> '$.a' AS a, unixepoch() AS t FROM notes"
# error:
i = "--sql\nUPDATE notes SET body = tags.name FROM tags WHERE tags.note_id = notes.id"
# error:
j = "--sql\nSELECT n.id AS id FROM tags AS t RIGHT JOIN notes AS n ON n.id = t.note_id WHERE meta IS DISTINCT FROM body"
```

## A query file without a schema

```toml
[tool.sqlty]
version = ">=16"
schema = []
```

```sql
-- name: everyone
-- error: [select-star-no-schema] "SELECT * used but no schema available"
SELECT * FROM users;
```
