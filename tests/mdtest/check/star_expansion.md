# SELECT * Checks

`select-star` reports a star in the result columns, because it shapes the row type. Without a
schema the columns of `*` are unknown instead.

## Without a schema

Inference gives no type and the annotation is not compared with a guess. Explicit columns are
not stars.

```python
from sqlty import SQL, UNTYPED
# error: [select-star-no-schema] "SELECT * used but no schema available"
q = SQL[tuple[int]]("--sql\nSELECT * FROM users")
# error: [select-star-no-schema] "SELECT * used but no schema available"
r = SQL[tuple[int, int]]("--sql\nSELECT id, * FROM users")
# error: [select-star-no-schema] "SELECT u.* used but no schema available"
s = SQL[tuple[int]]("--sql\nSELECT u.* FROM users u")
# error: [select-star-no-schema] "SELECT * used but no schema available"
# error: [untyped-query] "SQL[UNTYPED] has no inferable row type: `*` is not expanded; add a schema"
t = SQL[UNTYPED]("--sql\nSELECT id::INTEGER, * FROM users")
u = SQL[tuple[int, str]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

## With a schema

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL);
CREATE TABLE orders (id INTEGER NOT NULL, user_id INTEGER NOT NULL);
```

A qualified `u.*`, a star after other columns, and lowercase or extra whitespace are all stars.
The diagnostic names the stars of each clause. `RETURNING *` shapes the row type of `INSERT`,
`UPDATE` and `DELETE` like `SELECT *` does. A CTE's columns flow into the query that reads it,
so a star there changes the result as much as one in the outer `SELECT`, including a
data-modifying CTE's `RETURNING *`. A star in `EXISTS` or `count(*)` does not shape the row type.

```python
from sqlty import SQL

# error: [select-star] "SELECT * used — expand to explicit column list"
a = SQL[tuple[int, str]]("--sql\nSELECT * FROM users")
# error: [select-star] "SELECT u.* used — expand to explicit column list"
b = SQL[tuple[int, str]]("--sql\nSELECT u.* FROM users u")
# error: [select-star] "SELECT * used — expand to explicit column list"
c = SQL[tuple[int, int, str]]("--sql\nSELECT id, * FROM users")
# error: [select-star] "SELECT * used — expand to explicit column list"
d = SQL[tuple[int, str]]("--sql\nselect  * from users")
# error: [select-star] "SELECT u.* used — expand to explicit column list"
e = SQL[tuple[int, str, int]]("--sql\nSELECT u.*, o.id FROM users u JOIN orders o ON o.user_id = u.id")
# error: [select-star] "SELECT u.*, o.* used — expand to explicit column list"
f = SQL[tuple[int, str, int, int]]("--sql\nSELECT u.*, o.* FROM users u JOIN orders o ON o.user_id = u.id")
# error: [select-star] "SELECT u.* used — expand to explicit column list"
g = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users UNION SELECT u.* FROM users u")
# error: [select-star] "SELECT d.* used — expand to explicit column list"
h = SQL[tuple[int, str]]("--sql\nSELECT d.* FROM (SELECT id, name FROM users) d")
# error: [select-star] "SELECT public.users.* used — expand to explicit column list"
i = SQL[tuple[int, str]]("--sql\nSELECT public.users.* FROM public.users")
# error: [select-star] "RETURNING * used — expand to explicit column list"
j = SQL[tuple[int, str]]("--sql\nINSERT INTO users (id, name) VALUES (1, 'a') RETURNING *")
# error: [select-star] "RETURNING users.* used — expand to explicit column list"
k = SQL[tuple[int, str]]("--sql\nUPDATE users SET name = 'b' WHERE id = 1 RETURNING users.*")
# error: [select-star] "RETURNING * used — expand to explicit column list"
l = SQL[tuple[int, str]]("--sql\nDELETE FROM users WHERE id = 1 RETURNING *")
m = SQL[tuple[int]]("--sql\nINSERT INTO users (id, name) VALUES (1, 'a') RETURNING id")
# error: [select-star] "WITH u AS (SELECT *) used — expand to explicit column list"
n = SQL[tuple[int]]("--sql\nWITH u AS (SELECT * FROM users) SELECT id FROM u")
# error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
# error: [select-star] "WITH d AS (RETURNING *) used — expand to explicit column list"
o = SQL[tuple[int]]("--sql\nWITH d AS (DELETE FROM users RETURNING *) SELECT id FROM d")
# error: [select-star] "WITH u AS (SELECT u.*) and SELECT * used — expand to explicit column list"
p = SQL[tuple[int, str]]("--sql\nWITH u AS (SELECT u.* FROM users u) SELECT * FROM u")
# error: [narrow-type] "SQL[tuple[str, str]] should be SQL[tuple[int, str]]"
# error: [select-star] "SELECT * used — expand to explicit column list"
stale = SQL[tuple[str, str]]("--sql\nselect * FROM users")
q = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE EXISTS (SELECT * FROM users)")
r = SQL[tuple[int]]("--sql\nSELECT count(*)::INTEGER FROM users")
```

### With the rule ignored

```toml
[tool.sqlty.rules]
select-star = "ignore"
```

```python
from sqlty import SQL
q = SQL[tuple[int, str]]("--sql\nSELECT * FROM users")
# error:
```
