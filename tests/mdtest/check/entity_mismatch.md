# entity-mismatch

```toml
[tool.sqlty.rules]
entity-mismatch = "warn"
foreign-key-mismatch = "ignore"
stale-type = "ignore"
narrow-type = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE products (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers, total INTEGER NOT NULL);
CREATE TABLE order_items (
    order_id INTEGER NOT NULL REFERENCES orders,
    product_id INTEGER NOT NULL REFERENCES products (id),
    PRIMARY KEY (order_id, product_id)
);
CREATE TABLE vip (customer_id INTEGER PRIMARY KEY REFERENCES customers);
CREATE TABLE employees (id INTEGER PRIMARY KEY, manager_id INTEGER REFERENCES employees);
```

## Entity mismatches

Different entities are reported; two columns of one composite key are told apart by their column.

A foreign key holds keys of the column it references, through any number of foreign keys, a
self-reference included. `USING` compares the named columns. Columns that are no key, constants,
CTEs and derived tables carry no entity.

A subquery with a CTE or a set operation is judged too, read by the same reader as
`foreign-key-mismatch`.

```python
from sqlty import SQL

# error: [entity-mismatch] "products.id holds products keys, orders.customer_id holds customers keys"
a = SQL[tuple[str]]("--sql\nSELECT p.name FROM orders o JOIN products p ON p.id = o.customer_id")
# error: [entity-mismatch] "order_items.product_id holds products keys, orders.id holds orders keys"
b = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o, order_items i WHERE i.product_id = o.id")
# error: [entity-mismatch] "orders.customer_id holds customers keys, orders.id holds orders keys"
c = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.total = 3 OR o.customer_id <> o.id")
# error: [entity-mismatch] "products.id holds products keys, orders.customer_id holds customers keys"
d = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o JOIN products p ON p.id IN (o.customer_id, 3)")
# error: [entity-mismatch] "orders.customer_id holds customers keys, products.id holds products keys"
e = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id IN (SELECT id FROM products)")
# error: [entity-mismatch] "order_items.order_id holds orders keys, vip.customer_id holds customers keys"
f = SQL[tuple[int]]("--sql\nSELECT 1 FROM vip v JOIN order_items i ON i.order_id = v.customer_id")

# Two columns of one composite key are told apart by their column:
# error: [entity-mismatch] "order_items.order_id holds orders keys, order_items.product_id holds products keys"
q = SQL[tuple[int]]("--sql\nSELECT 1 FROM order_items a JOIN order_items b ON a.order_id = b.product_id")

# Same entity
g = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN customers c ON c.id = o.customer_id")
h = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id IN (SELECT customer_id FROM vip)")
i = SQL[tuple[int]]("--sql\nSELECT 1 FROM vip v JOIN orders o ON o.customer_id = v.customer_id")
j = SQL[tuple[int]]("--sql\nSELECT e.id FROM employees e JOIN employees m ON m.id = e.manager_id")
k = SQL[tuple[int]]("--sql\nSELECT v.customer_id FROM vip v JOIN orders USING (customer_id)")
l = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN order_items i ON i.order_id = o.id")

# Not judged
m = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.total = o.id")
n = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o WHERE o.customer_id = 3")
o = SQL[tuple[int]]("--sql\nWITH orders AS (SELECT 1 AS id) SELECT 1 FROM orders o JOIN products p ON p.id = o.id")
p = SQL[tuple[int]]("--sql\nSELECT 1 FROM (SELECT customer_id AS id FROM orders) o JOIN products p ON p.id = o.id")

# In subqueries of conditions
# error: [entity-mismatch] "products.id holds products keys, orders.customer_id holds customers keys"
r = SQL[tuple[int]]("--sql\nSELECT 1 WHERE EXISTS (WITH c AS (SELECT 1 FROM orders o JOIN products p ON p.id = o.customer_id) SELECT 1 FROM c)")
# error: [entity-mismatch] "products.id holds products keys, customers.id holds customers keys"
s = SQL[tuple[int]]("--sql\nSELECT 1 WHERE 1 IN (SELECT 2 UNION SELECT 1 FROM customers c JOIN products p ON p.id = c.id)")
```

## With `foreign-key-mismatch` on

A comparison both rules report is reported by `foreign-key-mismatch` only.

```toml
[tool.sqlty.rules]
foreign-key-mismatch = "warn"
```

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def run(query: Annotated[LiteralString, SQL], /) -> None: ...

# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
a = SQL[tuple[str]]("--sql\nSELECT p.name FROM orders o JOIN products p ON p.id = o.customer_id")
# error: [entity-mismatch] "products.id holds products keys, customers.id holds customers keys"
b = SQL[tuple[str]]("--sql\nSELECT p.name FROM customers c JOIN products p ON p.id = c.id")
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
# error: [entity-mismatch] "products.id holds products keys, customers.id holds customers keys"
c = SQL[tuple[int]]("--sql\nSELECT 1 FROM orders o, customers c, products p WHERE p.id IN (o.customer_id, c.id)")

# A query passed to a helper too
# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
run("SELECT p.name FROM orders o JOIN products p ON p.id = o.customer_id")
```

## Foreign keys in a cycle

Tables that reference each other, one key `DEFERRABLE`, hold the same keys.

`schema.sql`:

```sql
CREATE TABLE orgs (id INT PRIMARY KEY);
CREATE TABLE users (id INT PRIMARY KEY);
CREATE TABLE profiles (id INT PRIMARY KEY REFERENCES users (id));
ALTER TABLE users ADD FOREIGN KEY (id) REFERENCES profiles (id) DEFERRABLE INITIALLY DEFERRED;
```

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

```python
from sqlty import SQL

a = SQL[tuple[int]]("--sql\nSELECT 1 FROM users u JOIN profiles p ON p.id = u.id")
# error: [entity-mismatch] "users.id holds profiles keys, orgs.id holds orgs keys"
b = SQL[tuple[int]]("--sql\nSELECT 1 FROM users u JOIN orgs o ON u.id = o.id")
```

## Renamed key columns

A column renamed by `ALTER TABLE ... RENAME COLUMN` keeps the keys it is part of.

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY);
CREATE TABLE codes (id INTEGER, code INTEGER, pair_a INTEGER, pair_b INTEGER, UNIQUE (pair_a, pair_b));
CREATE UNIQUE INDEX codes_id ON codes (id);
ALTER TABLE codes ADD CONSTRAINT codes_code UNIQUE (code);
ALTER TABLE codes RENAME COLUMN id TO key;
ALTER TABLE codes RENAME COLUMN code TO label;
ALTER TABLE codes RENAME COLUMN pair_a TO first;
```

```python
from sqlty import SQL

# error: [entity-mismatch] "codes.key holds codes keys, customers.id holds customers keys"
a = SQL[tuple[int]]("--sql\nSELECT 1 FROM codes k JOIN customers c ON k.key = c.id")
# error: [entity-mismatch] "codes.label holds codes keys, customers.id holds customers keys"
b = SQL[tuple[int]]("--sql\nSELECT 1 FROM codes k JOIN customers c ON k.label = c.id")
# error: [entity-mismatch] "codes.first holds codes keys, customers.id holds customers keys"
c = SQL[tuple[int]]("--sql\nSELECT 1 FROM codes k JOIN customers c ON k.first = c.id")
```

## Columns MySQL renames with `CHANGE`

```toml
[tool.sqlty]
dialect = "mysql"
```

`schema.sql`:

```sql
CREATE TABLE customers (id INT PRIMARY KEY);
CREATE TABLE codes (id INT, code INT, UNIQUE KEY codes_code (code));
ALTER TABLE codes CHANGE code label INT;
```

```python
from sqlty import SQL

# error: [entity-mismatch] "codes.label holds codes keys, customers.id holds customers keys"
a = SQL[tuple[int]]("-- sql\nSELECT 1 FROM codes k JOIN customers c ON k.label = c.id")
```
