# SELECT * Checks

`select-star` reports a star in the result columns, because it shapes the row type. Without a
schema the columns of `*` are unknown instead.

## Without a schema

Inference gives no type and the annotation is not compared with a guess. Explicit columns are
not stars.

```python
from sqlty import SQL, UNTYPED
# error: [select-star-no-schema] "SELECT * used but no schema available"
r = SQL[tuple[int, int]]("--sql\nSELECT id, * FROM users")
# error: [select-star-no-schema] "SELECT u.* used but no schema available"
s = SQL[tuple[int]]("--sql\nSELECT u.* FROM users u")
# error: [select-star-no-schema] "SELECT * used but no schema available"
# error: [untyped-query] "SQL[UNTYPED] has no inferable row type: `*` is not expanded; add a schema"
t = SQL[UNTYPED]("--sql\nSELECT id::INTEGER, * FROM users")
u = SQL[tuple[int, str]]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

A CTE's star over [explicit columns](#a-ctes-star-over-explicit-columns) needs no schema.

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nWITH s AS (SELECT 1 AS n), r AS (SELECT s.* FROM s) SELECT n FROM r")
# error: [select-star-no-schema] "WITH r AS (SELECT *) used but no schema available"
b = SQL[tuple[int]]("--sql\nWITH r AS (SELECT * FROM users) SELECT id::INTEGER FROM r")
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
so a star over a table there changes the result as much as one in the outer `SELECT`, including
a data-modifying CTE's `RETURNING *`. A star in `EXISTS` or `count(*)` does not shape the row type.

```python
from sqlty import SQL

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
m = SQL[tuple[int]]("--sql\nINSERT INTO users (id, name) VALUES (1, 'a') RETURNING id")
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

### A CTE's star over explicit columns

A star in a CTE is not reported when the query itself lists every column it stands for: each
relation it reads is an earlier CTE or a derived table whose columns are explicit. The outer
`SELECT` still reports every star, because that star is the row type.

```python
from sqlty import SQL

a = SQL[tuple[int, int]]("""--sql
    WITH spent AS (SELECT user_id, count(*)::INT AS n FROM orders GROUP BY user_id),
    ranked AS (SELECT spent.*, rank() OVER (ORDER BY n DESC)::INT AS position FROM spent)
    SELECT user_id, position FROM ranked""")
b = SQL[tuple[int]]("--sql\nWITH s AS (SELECT id FROM users), r AS (SELECT * FROM s), q AS (SELECT r.* FROM r) SELECT id FROM q")
c = SQL[tuple[int]]("--sql\nWITH s AS (SELECT id FROM users), r AS (SELECT x.* FROM s x) SELECT id FROM r")
d = SQL[tuple[int]]("--sql\nWITH r AS (SELECT d.* FROM (SELECT id FROM users) d) SELECT id FROM r")
e = SQL[tuple[int]]("--sql\nWITH s AS (SELECT id FROM users), r AS (SELECT s.* FROM s JOIN orders o ON o.user_id = s.id) SELECT id FROM r")
f = SQL[tuple[int]]("--sql\nWITH s AS (VALUES (1), (2)), r AS (SELECT * FROM s) SELECT column1 FROM r")
g = SQL[tuple[int]]("--sql\nWITH s AS (INSERT INTO users (id, name) VALUES (1, 'a') RETURNING id), r AS (SELECT * FROM s) SELECT id FROM r")
h = SQL[tuple[int]]("--sql\nWITH r AS (WITH s AS (SELECT id FROM users) SELECT * FROM s) SELECT id FROM r")
i = SQL[tuple[int]]("--sql\nWITH RECURSIVE r AS (SELECT 1 AS n UNION ALL SELECT r.* FROM r WHERE n < 0) SELECT n FROM r")
# error: [select-star] "SELECT * used — expand to explicit column list"
j = SQL[tuple[int]]("--sql\nWITH s AS (SELECT id FROM users), r AS (SELECT * FROM s) SELECT * FROM r")
```

### A CTE's star that reaches a table

A star is reported when any column it stands for comes from a table or view, however many stars,
CTEs or derived tables lie between, and so is each star on the way. Of several stars in one list,
only those are named. `TABLE t` is reported as the
`SELECT * FROM t` it stands for, a CTE named after the table it reads is still a star over the table, and a CTE's column aliases
rename its first columns without fixing how many there are.

```python
from sqlty import SQL

# error: [select-star] "WITH s AS (SELECT *) and WITH r AS (SELECT s.*) used — expand to explicit column list"
a = SQL[tuple[int]]("--sql\nWITH s AS (SELECT * FROM users), r AS (SELECT s.* FROM s) SELECT id FROM r")
# error: [select-star] "WITH r AS (FROM (SELECT *) d) and WITH r AS (SELECT d.*) used — expand to explicit column list"
b = SQL[tuple[int]]("--sql\nWITH r AS (SELECT d.* FROM (SELECT * FROM users) d) SELECT id FROM r")
# error: [select-star] "WITH r AS (SELECT *) used — expand to explicit column list"
c = SQL[tuple[str]]("--sql\nWITH s AS (SELECT id AS sid FROM users), r AS (SELECT * FROM s JOIN users u ON u.id = s.sid) SELECT name FROM r")
# error: [select-star] "WITH s AS (SELECT *) and WITH r AS (SELECT s.*) used — expand to explicit column list"
d = SQL[tuple[int]]("--sql\nWITH s AS (TABLE users), r AS (SELECT s.* FROM s) SELECT id FROM r")
# error: [select-star] "WITH users AS (SELECT *) used — expand to explicit column list"
e = SQL[tuple[int]]("--sql\nWITH users AS (SELECT * FROM users) SELECT id FROM users")
# error: [select-star] "WITH s AS (SELECT *) and WITH r AS (SELECT s.*) used — expand to explicit column list"
f = SQL[tuple[int]]("--sql\nWITH s(x) AS (SELECT * FROM users), r AS (SELECT s.* FROM s) SELECT x FROM r")
# error: [select-star] "WITH s AS (RETURNING *) and WITH r AS (SELECT *) used — expand to explicit column list"
g = SQL[tuple[int]]("--sql\nWITH s AS (INSERT INTO users (id, name) VALUES (1, 'a') RETURNING *), r AS (SELECT * FROM s) SELECT id FROM r")
# error: [select-star] "WITH r AS (SELECT u.*) used — expand to explicit column list"
j = SQL[tuple[str]]("--sql\nWITH s AS (SELECT id AS sid FROM users), r AS (SELECT s.*, u.* FROM s JOIN users u ON u.id = s.sid) SELECT name FROM r")
# error: [select-star] "WITH r AS (SELECT *) and WITH r AS (SELECT r.*) used — expand to explicit column list"
h = SQL[tuple[int]]("--sql\nWITH RECURSIVE r AS (SELECT * FROM users UNION ALL SELECT r.* FROM r WHERE id < 0) SELECT id FROM r")
# error: [select-star] "WITH r AS (SELECT public.users.*) used — expand to explicit column list"
i = SQL[tuple[int]]("--sql\nWITH users AS (SELECT 1 AS n), r AS (SELECT public.users.* FROM public.users) SELECT r.id FROM r JOIN users ON users.n = r.id")
```

### A derived table's star

A subquery in `FROM` follows the rule of a CTE, in the outer `SELECT`, in a CTE and in another
subquery. A subquery elsewhere does not shape the row type. Naming a join in parentheses writes no
star, but a star over that name is one over its tables.

```python
from sqlty import SQL

# error: [select-star] "FROM (SELECT *) d used — expand to explicit column list"
a = SQL[tuple[int]]("--sql\nSELECT d.id FROM (SELECT * FROM users) d")
# error: [select-star] "FROM (SELECT *) d and SELECT d.* used — expand to explicit column list"
b = SQL[tuple[int, str]]("--sql\nSELECT d.* FROM (SELECT * FROM users) d")
# error: [select-star] "FROM (SELECT o.*) o used — expand to explicit column list"
c = SQL[tuple[int, int]]("--sql\nSELECT u.id, o.id FROM users u JOIN LATERAL (SELECT o.* FROM orders o WHERE o.user_id = u.id LIMIT 1) o ON true")
# error: [select-star] "FROM (FROM (SELECT *) a) b used — expand to explicit column list"
d = SQL[tuple[int]]("--sql\nSELECT b.id FROM (SELECT a.id FROM (SELECT * FROM users) a) b")
# error: [select-star] "FROM (SELECT *) used — expand to explicit column list"
e = SQL[tuple[int]]("--sql\nSELECT id FROM (SELECT * FROM users)")
# error: [select-star] "FROM (FROM (SELECT *) d) x used — expand to explicit column list"
f = SQL[tuple[int]]("--sql\nSELECT x.id FROM (users u JOIN (SELECT * FROM users) d ON d.id = u.id) x(id)")
g = SQL[tuple[int]]("--sql\nSELECT d.id FROM (SELECT s.* FROM (SELECT id FROM users) s) d")
h = SQL[tuple[int]]("--sql\nWITH s AS (SELECT id FROM users) SELECT d.id FROM (SELECT * FROM s) d")
k = SQL[tuple[int]]("--sql\nINSERT INTO orders (id, user_id) SELECT d.id, d.id FROM (SELECT * FROM users) d RETURNING id")
i = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE id IN (SELECT user_id FROM orders) AND EXISTS (SELECT * FROM (SELECT * FROM orders) o)")
# error: [select-star] "WITH r AS (SELECT x.*) used — expand to explicit column list"
j = SQL[tuple[int]]("--sql\nWITH r AS (SELECT x.* FROM (users u JOIN orders o ON o.user_id = u.id) x(uid)) SELECT uid FROM r")
```
