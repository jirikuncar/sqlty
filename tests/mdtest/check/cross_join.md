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
c = SQL("--sql\nSELECT u.id FROM users u, orders o WHERE u.id = 1 AND o.total > 0")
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

## Turned off

```toml
[tool.sqlty.rules]
cross-join = "ignore"
```

```python
from sqlty import SQL

# error:
a = SQL("--sql\nSELECT users.id AS u, orders.id AS o FROM users, orders")
```
