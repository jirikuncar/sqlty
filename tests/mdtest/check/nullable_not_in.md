# Lint: NOT IN over a value that can be NULL

`nullable-not-in` reports `NOT IN` over a subquery column that can be NULL, or a list that
holds a `NULL` literal: the comparison is never true once a NULL is among the values.

```toml
[tool.sqlty]
schema = "schema.sql"
dialect = "postgres"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE users (id INT PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE orders (id INT PRIMARY KEY, user_id INT REFERENCES users (id), total INT NOT NULL);
```

## Reported

The column that can be NULL is named, wherever the `NOT IN` is: `WHERE`, a nested
subquery, `DELETE` and `HAVING`.

```python
from sqlty import SQL

# error[44:81]: [nullable-not-in] "`NOT IN` over `user_id`, which can be NULL, is never true when it holds a NULL: use `NOT EXISTS`"
a = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT user_id FROM orders)")
# error: [nullable-not-in] "`NOT IN` over `max`, which can be NULL, is never true when it holds a NULL: use `NOT EXISTS`"
b = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT max(user_id) FROM orders)")
# error: [nullable-not-in] "`NOT IN` over `user_id`, which can be NULL, is never true when it holds a NULL: use `NOT EXISTS`"
c = SQL("--sql\nDELETE FROM users WHERE id NOT IN (SELECT o.user_id FROM orders o LEFT JOIN users u ON u.id = o.id)")
# error: [nullable-not-in] "`NOT IN` over `user_id`, which can be NULL, is never true when it holds a NULL: use `NOT EXISTS`"
d = SQL("--sql\nSELECT name FROM users WHERE EXISTS (SELECT 1 FROM orders o WHERE users.id NOT IN (SELECT user_id FROM orders))")
# error: [nullable-not-in] "`NOT IN` a list holding NULL is never true: drop the NULL"
e = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (1, (NULL))")
# error: [nullable-not-in] "`NOT IN` over a subquery column, which can be NULL, is never true when it holds a NULL: use `NOT EXISTS`"
f = SQL("--sql\nSELECT id FROM users u WHERE u.name NOT IN (SELECT 'x' || user_id FROM orders)")
```

## Fix

`--fix` rewrites a qualified, non-null `x NOT IN (SELECT y FROM ...)` into `NOT EXISTS`,
keeping the subquery's `WHERE`. It is reported without a fix where the rewrite could change
the rows or the SQL: a left side that can be NULL (`NULL NOT IN` filters the row out, `NOT
EXISTS` keeps it), one the subquery could capture or that is unqualified, a subquery with
`GROUP BY`, `DISTINCT`, `LIMIT` or a computed column, and one ending on a token sqlty does
not locate, such as `IS NULL`, a parenthesis or a join condition:

```python
from sqlty import SQL

a = SQL("--sql\nSELECT id FROM users u WHERE u.id NOT IN (SELECT o.user_id FROM orders o WHERE o.total > 1)")
b = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT user_id FROM orders)")
c = SQL("--sql\nSELECT id FROM users WHERE users.id NOT IN (SELECT user_id FROM orders JOIN users ON users.id = orders.id)")
d = SQL("--sql\nSELECT id FROM users u WHERE u.id NOT IN (SELECT DISTINCT user_id FROM orders)")
e = SQL("--sql\nSELECT id FROM users u WHERE u.name NOT IN (SELECT 'x' || user_id FROM orders)")
f = SQL("--sql\nSELECT id FROM users u WHERE u.id NOT IN (SELECT o.user_id FROM orders o WHERE o.user_id IS NOT NULL OR o.total IS NULL)")
g = SQL("--sql\nSELECT id FROM users u WHERE u.id NOT IN (SELECT o.user_id FROM orders o WHERE (o.total > 1))")
h = SQL("--sql\nSELECT id FROM users u WHERE u.id NOT IN (SELECT o.user_id FROM orders o JOIN users x ON x.id = o.id)")
i = SQL("--sql\nSELECT id FROM orders o WHERE o.user_id NOT IN (SELECT x.user_id FROM orders x)")
# fixed: from sqlty import SQL
# fixed:
# fixed: a = SQL("--sql\nSELECT id FROM users u WHERE NOT EXISTS (SELECT 1 FROM orders o WHERE (o.total > 1) AND o.user_id = u.id)")
# fixed: b = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT user_id FROM orders)")
# fixed: c = SQL("--sql\nSELECT id FROM users WHERE users.id NOT IN (SELECT user_id FROM orders JOIN users ON users.id = orders.id)")
# fixed: d = SQL("--sql\nSELECT id FROM users u WHERE u.id NOT IN (SELECT DISTINCT user_id FROM orders)")
# fixed: e = SQL("--sql\nSELECT id FROM users u WHERE u.name NOT IN (SELECT 'x' || user_id FROM orders)")
# fixed: f = SQL("--sql\nSELECT id FROM users u WHERE u.id NOT IN (SELECT o.user_id FROM orders o WHERE o.user_id IS NOT NULL OR o.total IS NULL)")
# fixed: g = SQL("--sql\nSELECT id FROM users u WHERE u.id NOT IN (SELECT o.user_id FROM orders o WHERE (o.total > 1))")
# fixed: h = SQL("--sql\nSELECT id FROM users u WHERE u.id NOT IN (SELECT o.user_id FROM orders o JOIN users x ON x.id = o.id)")
# fixed: i = SQL("--sql\nSELECT id FROM orders o WHERE o.user_id NOT IN (SELECT x.user_id FROM orders x)")
```

## Not reported

A column the subquery proves non-null, `IN` without `NOT`, `NOT EXISTS`, a list without
`NULL`, and a subquery with a parameter, whose value sqlty doesn't know:

```python
from sqlty import SQL

a = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT user_id FROM orders WHERE user_id IS NOT NULL)")
b = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT COALESCE(user_id, 0) FROM orders)")
c = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT u.id FROM orders o JOIN users u ON u.id = o.user_id)")
d = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT total FROM orders) AND id IN (SELECT user_id FROM orders)")
e = SQL("--sql\nSELECT id FROM users u WHERE NOT EXISTS (SELECT 1 FROM orders o WHERE o.user_id = u.id)")
f = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (1, 2)")
g = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT user_id FROM orders WHERE total > %s)")
# error:
```

## Turned off

```toml
[tool.sqlty.rules]
nullable-not-in = "ignore"
```

```python
from sqlty import SQL

# error:
a = SQL("--sql\nSELECT id FROM users WHERE id NOT IN (SELECT user_id FROM orders)")
```
