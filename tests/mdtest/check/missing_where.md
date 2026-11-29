# Lint: UPDATE and DELETE without WHERE

`missing-where` reports an `UPDATE` or `DELETE` with no `WHERE`, on its keyword.

```toml
[tool.sqlty.rules]
stale-rewrite = "ignore"
```

## PostgreSQL

```python
from sqlty import SQL

# error[17:23]: [missing-where] "`DELETE` without `WHERE` removes every row of `sessions`: add a `WHERE`, or `WHERE true` to mean it"
a = SQL("--sql\nDELETE FROM sessions")
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
b = SQL("--sql\nUPDATE users SET name = 'x'")
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
c = SQL("--sql\nUPDATE users AS u SET name = o.name FROM old AS o")
d = SQL("--sql\nDELETE FROM users USING old WHERE false OR true")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
e = SQL("--sql\nDELETE FROM users USING old")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
f = SQL("--sql\nWITH d AS (DELETE FROM users RETURNING id) SELECT id FROM d")
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
g = SQL("--sql\nWITH u AS (UPDATE users SET name = 'x' RETURNING id) SELECT id FROM u")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `public.users`: add a `WHERE`, or `WHERE true` to mean it"
h = SQL("--sql\ndelete from public.users")
```

Any `WHERE` is the opt-in:

```python
from sqlty import SQL

a = SQL("--sql\nDELETE FROM sessions WHERE true")
b = SQL("--sql\nUPDATE users SET name = 'x' WHERE id = 1")
c = SQL("--sql\nWITH d AS (DELETE FROM users WHERE id = 1 RETURNING id) SELECT id FROM d")
d = SQL("--sql\nSELECT 1")
e = SQL("--sql\nINSERT INTO users (id) VALUES (1)")
f = SQL("--sql\nEXPLAIN DELETE FROM sessions")
# error:
```

Ignored by a comment:

```python
from sqlty import SQL

a = SQL("--sql\nDELETE FROM sessions")  # sqlty: ignore[missing-where]
# error:
```

## A `.sql` file of named queries

```sql
-- name: purge!
-- error: [missing-where] "`DELETE` without `WHERE` removes every row of `sessions`: add a `WHERE`, or `WHERE true` to mean it"
DELETE FROM sessions;

-- name: expire!
-- error:
DELETE FROM sessions WHERE true;
```

## Migrations are not checked

Their own rules, such as `unbatched-backfill`, report such a statement.

`against.sql`:

```sql
CREATE TABLE sessions (id BIGINT PRIMARY KEY);
```

```sql migration
-- error: [unbatched-backfill]
DELETE FROM sessions;
```

## MySQL

`LIMIT` bounds the rows, so it is not reported.

```toml
[tool.sqlty]
dialect = "mysql"
```

```python
from sqlty import SQL

a = SQL("-- sql\nDELETE FROM sessions LIMIT 10")
b = SQL("-- sql\nUPDATE users SET name = 'x' ORDER BY id LIMIT 1")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `sessions`: add a `WHERE`, or `WHERE true` to mean it"
c = SQL("-- sql\nDELETE FROM sessions")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `sessions`: add a `WHERE`, or `WHERE true` to mean it"
d = SQL("-- sql\nDELETE s FROM sessions AS s JOIN users AS u ON u.id = s.user_id")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `sessions`: add a `WHERE`, or `WHERE true` to mean it"
f = SQL("-- sql\nDELETE `s` FROM sessions AS `s`")
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
e = SQL("-- sql\nUPDATE users AS u JOIN old AS o ON o.id = u.id SET u.name = o.name")
```

## SQLite

```toml
[tool.sqlty]
dialect = "sqlite"
```

```python
from sqlty import SQL

# error: [missing-where] "`DELETE` without `WHERE` removes every row of `sessions`: add a `WHERE`, or `WHERE true` to mean it"
a = SQL("--sql\nDELETE FROM sessions")
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
b = SQL("--sql\nUPDATE OR IGNORE users SET name = 'x'")
c = SQL("--sql\nUPDATE users SET name = 'x' WHERE id = 1")
```
