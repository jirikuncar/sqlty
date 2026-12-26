# Lint: tables joined by no condition

`cross-join` reports a table of a `FROM` that no `ON`, `USING`, `NATURAL` or `WHERE` condition
connects to the others: its rows pair with every row of theirs.

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL, data JSONB);
CREATE TABLE orders (id INT PRIMARY KEY, user_id INT, total INT);
CREATE TABLE items (id INT PRIMARY KEY, order_id INT);
CREATE TABLE rates (code TEXT, day INT, rate INT, PRIMARY KEY (code, day));
```

## Reported

The first table of each part no condition reaches is named, on its name: a comma join, `ON
TRUE`, a condition on one table only, a third table left out, and a `FROM` in a subquery.

```python
from sqlty import SQL

# error[66:72]: [cross-join] "`orders` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
a = SQL("--sql\nSELECT users.id AS u, orders.id AS o FROM users, orders")
# error: [cross-join] "`o` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
b = SQL("--sql\nSELECT u.id FROM users u JOIN orders o ON TRUE")
# error: [cross-join] "`o` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
c = SQL("--sql\nSELECT u.id FROM users u, orders o WHERE u.id > 1 AND o.total > 0")
# error: [cross-join] "`i` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
d = SQL("--sql\nSELECT u.id FROM users u LEFT JOIN orders o ON o.user_id = u.id, items i")
# error: [cross-join] "`i` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
e = SQL("--sql\nSELECT u.id FROM users u WHERE u.id IN (SELECT o.user_id FROM orders o, items i)")
# error: [cross-join] "`g` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
f = SQL("--sql\nSELECT u.id FROM users u, generate_series(1, 3) g")
# error: [cross-join] "`o` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
g = SQL("--sql\nSELECT u.id FROM users u, orders o, (SELECT count(*) AS n FROM items) t")
```

## Not reported

A condition naming both tables, directly or through a third, even under `OR`; `USING`,
`NATURAL`, `CROSS JOIN`, `LATERAL`, a function of a joined row, which joins the tables before
it, and a side of one row, a CTE of one included; and a condition with a subquery, which sqlty
doesn't place:

```python
from sqlty import SQL

a = SQL("--sql\nSELECT u.id FROM users u, orders o, items i WHERE o.user_id = u.id AND i.order_id = o.id")
b = SQL("--sql\nSELECT u.id FROM users u, orders o WHERE o.user_id = u.id OR o.total > 1")
c = SQL("--sql\nSELECT u.id FROM users u JOIN orders o USING (id) NATURAL JOIN items i")
d = SQL("--sql\nSELECT u.id FROM users u CROSS JOIN orders o")
e = SQL("--sql\nSELECT u.id FROM users u, LATERAL (SELECT o.id FROM orders o WHERE o.user_id = u.id) x")
f = SQL("--sql\nSELECT u.id FROM users u, jsonb_array_elements(u.data) e")
g = SQL("--sql\nSELECT u.id FROM users u, (SELECT count(*) AS n FROM orders) t, (SELECT o.id FROM orders o LIMIT 1) l, (VALUES (1)) v (n)")
h = SQL("--sql\nSELECT u.id FROM users u JOIN (orders o JOIN items i ON i.order_id = o.id) ON o.user_id = u.id")
i = SQL("--sql\nSELECT u.id FROM users u, orders o WHERE EXISTS (SELECT 1 FROM items i WHERE i.order_id = o.id AND u.id = 1)")
j = SQL("--sql\nSELECT u.id, i.id FROM users u, items i, jsonb_array_elements(u.data) e WHERE (e.value->>'id')::int = i.id")
k = SQL("--sql\nSELECT o.id FROM orders o, users u, LATERAL (SELECT i.order_id FROM items i WHERE i.order_id = o.id) x WHERE x.order_id = u.id")
l = SQL("--sql\nWITH totals AS (SELECT sum(total) AS s FROM orders) SELECT o.id, t.s FROM orders o, totals t")
m = SQL("--sql\nSELECT u.id FROM users u, (SELECT o.id FROM orders o ORDER BY o.id DESC FETCH FIRST 1 ROW ONLY) l")
# error:
```

## A key fixed to a value

A table whose primary or unique key the conditions equate to constants or parameters has one
row at most, so it multiplies nothing: in its `ON` or in `WHERE`, through a key that follows
another such table's columns, and in the body of a CTE or derived table, whose `LIMIT 1` or
aggregate counts too.

```python
from sqlty import SQL

on = SQL("--sql\nSELECT o.id, u.name FROM orders o LEFT JOIN users u ON u.id = %(author)s")
inner = SQL("--sql\nSELECT o.id, u.name FROM orders o JOIN users u ON %(author)s = u.id")
right = SQL("--sql\nSELECT o.id, u.name FROM users u RIGHT JOIN orders o ON u.id = %(author)s")
where = SQL("--sql\nSELECT o.id, u.name FROM orders o, users u WHERE u.id = 1 AND o.total > 0")
composite = SQL("--sql\nSELECT o.id, r.rate FROM orders o LEFT JOIN rates r ON r.code = 'EUR' AND r.day = %(day)s")
nested = SQL("--sql\nSELECT o.id FROM orders o LEFT JOIN (users u JOIN items i ON i.id = u.id) ON u.id = %(author)s")
follows = SQL("--sql\nSELECT o.id, i.id AS i FROM orders o LEFT JOIN users u ON u.id = %(author)s LEFT JOIN items i ON i.id = u.id")
using = SQL("--sql\nSELECT u.name FROM orders o JOIN items i USING (id), users u WHERE o.id = 1")
nested_with = SQL("--sql\nWITH a AS (WITH b AS (SELECT total FROM orders) SELECT sum(total) AS s FROM b) SELECT o.id, a.s FROM orders o LEFT JOIN a ON true")
cte = SQL("--sql\nWITH a AS (SELECT * FROM users WHERE id = %(author)s) SELECT o.id, a.name FROM orders o LEFT JOIN a ON true")
joined = SQL("--sql\nWITH a AS (SELECT u.name FROM users u JOIN items i ON i.id = u.id WHERE u.id = 1) SELECT o.id, a.name FROM orders o LEFT JOIN a ON true")
chained = SQL("--sql\nWITH a AS (SELECT id, name FROM users WHERE id = 1), b AS (SELECT name FROM a) SELECT o.id, b.name FROM orders o LEFT JOIN b ON true")
limited = SQL("--sql\nWITH a AS (SELECT name FROM users ORDER BY id LIMIT 1) SELECT o.id, a.name FROM orders o LEFT JOIN a ON true")
derived = SQL("--sql\nSELECT o.id, a.name FROM orders o LEFT JOIN (SELECT name FROM users WHERE id = 1) a ON true")
# error:
```

A part of a key, a range, a value of each row, a condition of an outer join on the side it
keeps whole, and a body that repeats its one row leave many rows. The message names `CROSS JOIN`
only for a table no outer join brings, since it drops the rows an outer join keeps.

```python
from sqlty import SQL

# error: [cross-join] "`r` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
part = SQL("--sql\nSELECT o.id, r.rate FROM orders o LEFT JOIN rates r ON r.code = 'EUR'")
# error: [cross-join] "`u` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
over = SQL("--sql\nSELECT o.id, u.name FROM orders o LEFT JOIN users u ON u.id > %(author)s")
# error: [cross-join] "`u` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
kept = SQL("--sql\nSELECT o.id, u.name FROM orders o LEFT JOIN users u ON o.id = %(id)s")
# error: [cross-join] "`o` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
kept_right = SQL("--sql\nSELECT o.id, u.name FROM users u RIGHT JOIN orders o ON o.id = %(id)s")
# error: [cross-join] "`u` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
full = SQL("--sql\nSELECT o.id, u.name FROM orders o FULL JOIN users u ON u.id > 1")
# error: [cross-join] "`u` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
group = SQL("--sql\nSELECT o.id FROM orders o LEFT JOIN (users u JOIN items i ON i.id = u.id) ON true")
# error: [cross-join] "`i` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
many = SQL("--sql\nSELECT o.id FROM orders o JOIN users u ON u.id = 1 JOIN items i ON i.order_id = u.id")
# error: [cross-join] "`a` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
body = SQL("--sql\nWITH a AS (SELECT name FROM users WHERE id > 1) SELECT o.id, a.name FROM orders o LEFT JOIN a ON true")
# error: [cross-join] "`a` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
repeated = SQL("--sql\nWITH a AS (SELECT generate_series(1, 3) AS n FROM users WHERE id = 1) SELECT o.id, a.n FROM orders o LEFT JOIN a ON true")
# error: [cross-join] "`a` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
series = SQL("--sql\nWITH a AS (SELECT generate_series(1, 3) AS n) SELECT o.id, a.n FROM orders o, a")
# error: [cross-join] "`a` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
ties = SQL("--sql\nWITH a AS (SELECT id FROM users ORDER BY name FETCH FIRST 1 ROWS WITH TIES) SELECT o.id, a.id AS a FROM orders o LEFT JOIN a ON true")
# error: [cross-join] "`i` is joined by no condition, so each of its rows pairs with every row of the other tables: add one, or write `CROSS JOIN` to mean it"
inside = SQL("--sql\nSELECT o.id FROM orders o LEFT JOIN (users u JOIN items i ON true) ON u.id = o.user_id")
# error: [cross-join] "`a` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
renamed = SQL("--sql\nWITH a AS (SELECT u.name FROM users u (name, id) WHERE u.id = 'x') SELECT o.id, a.name FROM orders o LEFT JOIN a ON true")
# error: [cross-join] "`a` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
inner_cte = SQL("--sql\nWITH a AS (SELECT name FROM users WHERE id = 1) SELECT s.id FROM (WITH a AS (SELECT name FROM users) SELECT o.id, a.name FROM orders o LEFT JOIN a ON true) s CROSS JOIN a")
# error: [cross-join] "`a` is joined by no condition, so each of its rows pairs with every row of the other tables: add one"
shadowed = SQL("--sql\nWITH a AS (WITH users AS (SELECT user_id AS id FROM orders) SELECT id FROM users WHERE id = 1) SELECT o.id, a.id AS a FROM orders o LEFT JOIN a ON true")
```
