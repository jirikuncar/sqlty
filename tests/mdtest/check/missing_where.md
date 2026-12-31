# Lint: UPDATE and DELETE without WHERE

`missing-where` reports an `UPDATE` or `DELETE` with no `WHERE`, or with a `WHERE` true by
its literals, on its keyword.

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
# error: [missing-where] "`WHERE false OR true` always holds, so `DELETE` removes every row of `users`: fix the `WHERE`, or write `WHERE true` to mean it"
d = SQL("--sql\nDELETE FROM users USING old WHERE false OR true")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
e = SQL("--sql\nDELETE FROM users USING old")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
f = SQL("--sql\nWITH d AS (DELETE FROM users RETURNING id) SELECT id FROM d")
# error: [missing-where] "`UPDATE` without `WHERE` changes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
g = SQL("--sql\nWITH u AS (UPDATE users SET name = 'x' RETURNING id) SELECT id FROM u")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `public.users`: add a `WHERE`, or `WHERE true` to mean it"
h = SQL("--sql\ndelete from public.users")

# A `WHERE` is the opt-in, and a comment can ignore the rule:
i = SQL("--sql\nDELETE FROM sessions WHERE true")
j = SQL("--sql\nUPDATE users SET name = 'x' WHERE id = 1")
k = SQL("--sql\nWITH d AS (DELETE FROM users WHERE id = 1 RETURNING id) SELECT id FROM d")
l = SQL("--sql\nSELECT 1")
m = SQL("--sql\nINSERT INTO users (id) VALUES (1)")
n = SQL("--sql\nEXPLAIN DELETE FROM sessions")
o = SQL("--sql\nDELETE FROM sessions")  # sqlty: ignore[missing-where]
```

## A `WHERE` true by its literals

A condition that holds for every row by its literals alone is reported like a missing one,
the judgment `constant-check` makes of a `CHECK`. A bare `WHERE true` stays the way to mean
every row.

```python
from sqlty import SQL

# error[17:23]: [missing-where] "`WHERE 1 = 1` always holds, so `DELETE` removes every row of `sessions`: fix the `WHERE`, or write `WHERE true` to mean it"
a = SQL("--sql\nDELETE FROM sessions WHERE 1 = 1")
# error: [missing-where] "`WHERE %s IS NULL OR true` always holds, so `DELETE` removes every row of `sessions`: fix the `WHERE`, or write `WHERE true` to mean it"
given = "--sql\nDELETE FROM sessions WHERE %s IS NULL OR true"
# error: [missing-where] "`WHERE 'a' = 'a'` always holds, so `UPDATE` changes every row of `users`: fix the `WHERE`, or write `WHERE true` to mean it"
b = SQL("--sql\nUPDATE users SET name = 'x' WHERE 'a' = 'a'")
# error: [missing-where] "`WHERE id = $1 OR 1 = 1` always holds, so `DELETE` removes every row of `sessions`: fix the `WHERE`, or write `WHERE true` to mean it"
c = SQL("--sql\nDELETE FROM sessions WHERE id = $1 OR 1 = 1")
# error: [missing-where] "`WHERE (1 = 1)` always holds, so `DELETE` removes every row of `sessions`: fix the `WHERE`, or write `WHERE true` to mean it"
d = SQL("--sql\nDELETE FROM sessions WHERE (1 = 1)")
# error: [missing-where] "`WHERE id = 1 OR true` always holds, so `DELETE` removes every row of `sessions`: fix the `WHERE`, or write `WHERE true` to mean it"
e = SQL("--sql\nDELETE FROM sessions WHERE id = 1 OR true")
# error: [missing-where] "`WHERE 1 = 1` always holds, so `UPDATE` changes every row of `users`: fix the `WHERE`, or write `WHERE true` to mean it"
f = SQL("--sql\nWITH u AS (UPDATE users SET name = 'x' WHERE 1 = 1 RETURNING id) SELECT id FROM u")

g = SQL("--sql\nDELETE FROM sessions WHERE (true)")
h = SQL("--sql\nDELETE FROM sessions WHERE $1 = $1")
i = SQL("--sql\nDELETE FROM sessions WHERE id = id")
j = SQL("--sql\nDELETE FROM sessions WHERE NULL = NULL")
k = SQL("--sql\nDELETE FROM sessions WHERE 1 = 2")
l = SQL("--sql\nDELETE FROM sessions WHERE id = 1 AND 1 = 1")
m = SQL("--sql\nSELECT id FROM sessions WHERE 1 = 1")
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

## A long condition is cut

```python
from sqlty import SQL

# error: [missing-where] "…` always holds, so `DELETE` removes every row of `users`: fix the `WHERE`"
q = SQL("--sql\nDELETE FROM users WHERE 'xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx' = 'xxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxxx'")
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
# error: [missing-where] "`WHERE ? = ? OR 1 = 1` always holds, so `DELETE` removes every row of `sessions`: fix the `WHERE`, or write `WHERE true` to mean it"
g = SQL("-- sql\nDELETE FROM sessions WHERE ? = ? OR 1 = 1")
h = SQL("-- sql\nDELETE FROM sessions WHERE ? = ?")
i = SQL("-- sql\nDELETE FROM sessions WHERE 1 = 1 LIMIT 10")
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
# error: [missing-where] "`WHERE 1 = 1` always holds, so `DELETE` removes every row of `sessions`: fix the `WHERE`, or write `WHERE true` to mean it"
d = SQL("--sql\nDELETE FROM sessions WHERE 1 = 1")
e = SQL("--sql\nDELETE FROM sessions WHERE id = ?1 OR ?1 = ?1")
```
