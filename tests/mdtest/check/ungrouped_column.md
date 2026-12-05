# ungrouped-column

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
ungrouped-column = "error"
stale-type = "ignore"
narrow-type = "ignore"
select-star = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, team TEXT);
CREATE TABLE orders (id INTEGER NOT NULL, user_id INTEGER NOT NULL, status TEXT NOT NULL, total INTEGER NOT NULL);
```

## Grouping

A column outside the `GROUP BY` and its aggregates is reported. A primary key covers its table's
other columns, and `orders` has none, so its `id` covers nothing. `*` and `t.*` select every
column of their tables, and a whole-row reference such as `row_to_json(o)` reads them all, so
each must be grouped. Columns of derived tables and CTEs have no primary key to group by.

A position in parentheses is a position, as PostgreSQL reads it. `*` over a `JOIN ... USING` or
`NATURAL JOIN` selects the merged column from the left table, so grouping by it or by the left
table's column covers it; the right table's own columns must still be grouped. A `RIGHT` or `FULL`
merge takes the column from the right or from both, and is not judged. Aggregates, window functions and subqueries hold their own columns, a column of an
unknown table is not judged, and a column of the outer query is grouped, or not, by the outer
query.

```python
from sqlty import SQL

# error: [ungrouped-column] "column `orders.total` must appear in GROUP BY"
a = SQL[tuple[str, int]]("--sql\nSELECT status, total FROM orders GROUP BY status")
# error: [ungrouped-column] "column `o.user_id` must appear in GROUP BY"
b = SQL[tuple[int, int]]("--sql\nSELECT o.user_id, count(*) FROM orders o")
# error: [ungrouped-column] "column `orders.id` must appear in GROUP BY"
c = SQL[tuple[int, int]]("--sql\nSELECT id + 1, count(*) FROM orders GROUP BY status")
# error: [ungrouped-column] "column `orders.status` must appear in GROUP BY"
d = SQL[tuple[str, int]]("--sql\nSELECT status, sum(total) FROM orders GROUP BY ROLLUP (user_id)")

# error: [ungrouped-column] "column `o.status` must appear in GROUP BY"
a = SQL[tuple[int, str, str, int]]("--sql\nSELECT u.id, u.name, o.status, count(*) FROM users u JOIN orders o ON o.user_id = u.id GROUP BY u.id")

# error: [ungrouped-column] "column `orders.id` must appear in GROUP BY"
# error: [ungrouped-column] "column `orders.total` must appear in GROUP BY"
a = SQL[tuple[int, int, str, int]]("--sql\nSELECT * FROM orders GROUP BY user_id, status")
# error: [ungrouped-column] "column `o.id` must appear in GROUP BY"
# error: [ungrouped-column] "column `o.status` must appear in GROUP BY"
# error: [ungrouped-column] "column `o.total` must appear in GROUP BY"
b = SQL[tuple[int, int, int, str, int]]("--sql\nSELECT o.*, count(*) FROM orders o GROUP BY o.user_id")
# error: [ungrouped-column] "column `o.*` must appear in GROUP BY"
c = SQL[tuple[int, str]]("--sql\nSELECT o.user_id, row_to_json(o)::text FROM orders o GROUP BY o.user_id")

# error: [ungrouped-column]
d = SQL[tuple[str, int]]("--sql\nSELECT s.status, count(*) FROM (SELECT status, total FROM orders) s GROUP BY total")
# error: [ungrouped-column]
e = SQL[tuple[int, int]]("--sql\nWITH t AS (SELECT total FROM orders) SELECT total, count(*) FROM t")
# error: [ungrouped-column] "column `unnamed_subquery.n` must appear in GROUP BY"
f = SQL[tuple[int, int, int]]("--sql\nSELECT orders.id, n, count(*) FROM orders, (SELECT 1 AS n) GROUP BY orders.id")

# error: [ungrouped-column] "column `orders.total` must appear in GROUP BY"
a = SQL[tuple[int, str, str | None, int, str, int]]("--sql\nSELECT * FROM users JOIN orders USING (id) GROUP BY id, user_id, status")
# error: [ungrouped-column] "column `users.name` must appear in GROUP BY"
# error: [ungrouped-column] "column `users.team` must appear in GROUP BY"
b = SQL[tuple[int, int, str, int, str, str | None]]("--sql\nSELECT * FROM orders JOIN users USING (id) GROUP BY orders.id, user_id, status, total")
# error: [ungrouped-column] "column `orders.id` must appear in GROUP BY"
c = SQL[tuple[int, int, str, int, str, str | None]]("--sql\nSELECT * FROM orders JOIN users USING (id) GROUP BY users.id, user_id, status, total")

# Grouped, not reported:
a = SQL[tuple[str, int]]("--sql\nSELECT status, sum(total) FROM orders GROUP BY status")
b = SQL[tuple[str, int]]("--sql\nSELECT o.status, sum(total) FROM orders AS o GROUP BY status")
c = SQL[tuple[str, int]]("--sql\nSELECT lower(status), count(*) FROM orders GROUP BY lower(status)")
d = SQL[tuple[str, int]]("--sql\nSELECT lower(status) AS s, count(*) FROM orders GROUP BY s")
e = SQL[tuple[str, int]]("--sql\nSELECT lower(status), count(*) FROM orders GROUP BY 1")
f = SQL[tuple[str | None, int | None]]("--sql\nSELECT status, sum(total) FROM orders GROUP BY ROLLUP (status)")
g = SQL[tuple[int, int]]("--sql\nSELECT user_id, status, count(*) FROM orders GROUP BY (user_id, status)")

h = SQL[tuple[int, str]]("--sql\nSELECT user_id, status FROM orders GROUP BY (1), (2)")

a = SQL[tuple[int, str, str | None, int]]("--sql\nSELECT u.*, count(*) FROM users u JOIN orders o ON o.user_id = u.id GROUP BY u.id")
b = SQL[tuple[str, int]]("--sql\nSELECT row_to_json(u)::text, count(*) FROM users u GROUP BY u.id")
c = SQL[tuple[int, int, str, int]]("--sql\nSELECT * FROM orders GROUP BY id, user_id, status, total")
d = SQL[tuple[str, int]]("--sql\nSELECT row_to_json(o)::text, count(*) FROM orders o GROUP BY o")
e = SQL[tuple[int, str, str | None, int, str, int]]("--sql\nSELECT * FROM users JOIN orders USING (id) GROUP BY users.id, user_id, status, total")
f = SQL[tuple[int, str, str | None, int, str, int]]("--sql\nSELECT * FROM users NATURAL JOIN orders GROUP BY users.id, user_id, status, total")
g = SQL[tuple[int, str, str | None, int | None, str | None, int | None]]("--sql\nSELECT * FROM users LEFT JOIN orders USING (id) GROUP BY id, user_id, status, total")
h = SQL[tuple[int, str | None, str | None, int, str, int]]("--sql\nSELECT * FROM users RIGHT JOIN orders USING (id) GROUP BY id")

a = SQL[tuple[int, int]]("--sql\nSELECT count(*), max(total) FROM orders")
b = SQL[tuple[int, int]]("--sql\nSELECT user_id, rank() OVER (ORDER BY user_id) FROM orders")
c = SQL[tuple[str, int]]("--sql\nSELECT status, (SELECT count(*) FROM users WHERE users.id = 1) FROM orders GROUP BY status")
e = SQL[tuple[int]]("--sql\nWITH t AS (SELECT status FROM orders) SELECT count(*) FROM t")
f = SQL[tuple[str, int]]("--sql\nSELECT status, count(*) FROM orders GROUP BY status HAVING max(total) > 1")

a = SQL[tuple[int | None]]("--sql\nSELECT (SELECT orders.total + count(*) FROM users u GROUP BY u.team LIMIT 1) FROM orders")
```

## `HAVING` and `ORDER BY`

`HAVING` and `ORDER BY` run after grouping, so their columns must be grouped too, and a
`HAVING` alone groups the query into one row. An `ORDER BY` key that names an output column,
by name, alias or position, or repeats a select-list expression, is that column; expressions
match whatever their case or table qualifiers.

```python
from sqlty import SQL

# error: [ungrouped-column] "column `users.name` must appear in GROUP BY"
a = SQL[tuple[int]]("--sql\nSELECT count(*) FROM users HAVING name = 'x'")
# error: [ungrouped-column] "column `orders.status` must appear in GROUP BY"
b = SQL[tuple[int]]("--sql\nSELECT user_id FROM orders GROUP BY user_id HAVING status = 'paid'")
# error: [ungrouped-column] "column `orders.total` must appear in GROUP BY"
c = SQL[tuple[str, int]]("--sql\nSELECT status, count(*) FROM orders GROUP BY status ORDER BY total")
# error: [ungrouped-column] "column `orders.total` must appear in GROUP BY"
d = SQL[tuple[int]]("--sql\nSELECT count(*) FROM orders ORDER BY total")

e = SQL[tuple[int]]("--sql\nSELECT user_id FROM orders GROUP BY user_id HAVING user_id > 1 AND max(total) > 1")
f = SQL[tuple[str]]("--sql\nSELECT u.name FROM users u GROUP BY u.id HAVING u.team = 'x' ORDER BY u.team")
g = SQL[tuple[str, int]]("--sql\nSELECT lower(status) AS s, count(*) AS n FROM orders GROUP BY lower(status) ORDER BY lower(status), s, n, 2, max(total)")
h = SQL[tuple[int]]("--sql\nSELECT total FROM orders ORDER BY status")
n1 = SQL[tuple[int, int]]("--sql\nSELECT o.id, count(*) FROM users u JOIN orders o ON o.user_id = u.id GROUP BY o.id ORDER BY id")
n2 = SQL[tuple[str]]("--sql\nSELECT total::text FROM orders GROUP BY 1 ORDER BY total")
n3 = SQL[tuple[str, int]]("--sql\nSELECT lower(o.status), count(*) FROM orders o GROUP BY 1 HAVING LOWER(status) > 'a' ORDER BY lower(STATUS)")
k = SQL[tuple[int, str]]("--sql\nSELECT user_id AS k, lower(status) FROM orders GROUP BY k, 2 HAVING user_id > 1 ORDER BY lower(status), user_id + 1")
# error: [ungrouped-column] "column `orders.status` must appear in GROUP BY"
m = SQL[tuple[str]]("--sql\nSELECT lower(status) AS s FROM orders GROUP BY 1 HAVING status > 'a'")
```

## MySQL

`ONLY_FULL_GROUP_BY` follows more dependencies than primary keys, so MySQL is
not judged.

```toml
[tool.sqlty]
dialect = "mysql"
```

```python
from sqlty import SQL

# error:
a = SQL[tuple[str, int]]("-- sql\nSELECT status, total FROM orders GROUP BY status")
```
