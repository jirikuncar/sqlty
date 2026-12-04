# fanout-aggregate, chasm-join and unproven-join

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
cross-join = "ignore"
unproven-join = "warn"
stale-type = "ignore"
narrow-type = "ignore"
nullable-mismatch = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY, segment TEXT NOT NULL);
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers, code TEXT, total NUMERIC NOT NULL);
CREATE TABLE order_items (id INTEGER PRIMARY KEY, order_id INTEGER NOT NULL REFERENCES orders, amount NUMERIC NOT NULL);
CREATE TABLE payments (id INTEGER PRIMARY KEY, order_id INTEGER NOT NULL REFERENCES orders, amount NUMERIC NOT NULL);
CREATE TABLE tags (order_id INTEGER NOT NULL REFERENCES orders, name TEXT NOT NULL);
CREATE TABLE codes (code TEXT UNIQUE, label TEXT);
CREATE TABLE indexed (code TEXT, label TEXT);
CREATE UNIQUE INDEX indexed_code ON indexed (code);
CREATE TABLE partial (code TEXT, label TEXT);
CREATE UNIQUE INDEX partial_code ON partial (code) WHERE label IS NOT NULL;
CREATE TABLE dropped (code TEXT, label TEXT, CONSTRAINT dropped_code UNIQUE (code));
ALTER TABLE dropped DROP CONSTRAINT dropped_code;
CREATE TABLE added (code TEXT, label TEXT);
ALTER TABLE added ADD CONSTRAINT added_code UNIQUE (code);
CREATE TABLE rates (code TEXT, day INTEGER, rate NUMERIC, PRIMARY KEY (code, day));
CREATE VIEW code_labels AS SELECT code, label FROM codes;
```

## Fan-out, keys and chasm joins

A parent's column aggregated over a join to its children; the children's
columns are not repeated.

`MAX`, `COUNT(DISTINCT)`, window and scalar-subquery aggregates, and aggregates of
the children's columns repeat nothing. `AVG` grouped by the repeated table's key is
safe: each group holds copies of one order, so `AVG(o.total)` is `o.total`. A CTE or
derived table grouped by the join column, or selected `DISTINCT`, has one row per
order; a CTE that selects a table's key keeps it.

`UNIQUE` columns and constraints, unique indexes without `WHERE`, and composite
keys fixed by a constant are keys; a partial index, a dropped constraint and a
view's columns are not. A self-join is named by its aliases. A scalar subquery
fixes a key as a constant does, when it reads no column of the joined table: the
latest item of each order, here. Its columns must be qualified.

Two one-to-many joins repeat each side's rows; without an aggregate nothing is wrong.



```python
from sqlty import SQL

# Fan-out
# error: [fanout-aggregate] "AVG(o.total) aggregates orders, whose rows repeat once per order_items row"
a = SQL[tuple[str, float, float]]("--sql\nSELECT c.segment, AVG(o.total), SUM(i.amount) FROM orders o JOIN customers c ON c.id = o.customer_id JOIN order_items i ON i.order_id = o.id GROUP BY c.segment")
# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per order_items row"
b = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o LEFT JOIN order_items i ON i.order_id = o.id")
# error: [fanout-aggregate] "SUM(total) aggregates orders, whose rows repeat once per order_items row"
c = SQL[tuple[float]]("--sql\nSELECT SUM(total) FROM orders, order_items WHERE order_id = orders.id")
# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per order_items row"
d = SQL[tuple[int]]("--sql\nSELECT o.id FROM orders o JOIN order_items i ON i.order_id = o.id GROUP BY o.id HAVING SUM(o.total) > 1")
# error: [fanout-aggregate] "COUNT(o.code) aggregates orders, whose rows repeat once per order_items row"
e = SQL[tuple[int]]("--sql\nSELECT COUNT(o.code) FROM orders o JOIN order_items i ON i.order_id = o.id AND i.amount > 0")

# a table without a key is the many side of a join to its parent's key
# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per tags row"
q = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN tags t ON t.order_id = o.id")

# Duplicate-safe aggregates
a = SQL[tuple[float, int, int]]("--sql\nSELECT MAX(o.total), COUNT(DISTINCT o.id), COUNT(*) FROM orders o JOIN order_items i ON i.order_id = o.id")
b = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) OVER () FROM orders o JOIN order_items i ON i.order_id = o.id")
c = SQL[tuple[int, float]]("--sql\nSELECT o.id, (SELECT SUM(total) FROM orders) FROM orders o JOIN order_items i ON i.order_id = o.id")
d = SQL[tuple[float]]("--sql\nSELECT SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id")
avg_by_key = SQL[tuple[int, float, float]]("--sql\nSELECT o.id, AVG(o.total), SUM(i.amount) FROM orders o JOIN order_items i ON i.order_id = o.id GROUP BY o.id")
avg_by_other = SQL[tuple[int, float]]("--sql\nSELECT i.order_id, AVG(o.total) FROM orders o JOIN order_items i ON i.order_id = o.id GROUP BY i.order_id")

# SUM and COUNT still count every copy
# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per order_items row"
sum_by_key = SQL[tuple[int, float]]("--sql\nSELECT o.id, SUM(o.total) FROM orders o JOIN order_items i ON i.order_id = o.id GROUP BY o.id")
# error: [fanout-aggregate] "AVG(o.total) aggregates orders, whose rows repeat once per order_items row"
avg_by_customer = SQL[tuple[int, float]]("--sql\nSELECT o.customer_id, AVG(o.total) FROM orders o JOIN order_items i ON i.order_id = o.id GROUP BY o.customer_id")
cte = SQL[tuple[str, float, float]]("--sql\nWITH t AS (SELECT order_id, SUM(amount) AS amount FROM order_items GROUP BY order_id) SELECT c.segment, AVG(o.total), SUM(t.amount) FROM orders o JOIN customers c ON c.id = o.customer_id JOIN t ON t.order_id = o.id GROUP BY c.segment")
distinct = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT DISTINCT order_id FROM order_items) i ON i.order_id = o.id")
groupecross = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT order_id AS id, COUNT(*) AS n FROM order_items GROUP BY 1) i ON i.id = o.id")
d = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o CROSS JOIN (SELECT MAX(amount) AS top FROM order_items) m")

# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per big row"
cte_no_key = SQL[tuple[float]]("--sql\nWITH big AS (SELECT id, order_id FROM order_items WHERE amount > 10) SELECT SUM(o.total) FROM orders o JOIN big ON big.order_id = o.id")
cte_key = SQL[tuple[float]]("--sql\nWITH big AS (SELECT id, total FROM orders WHERE total > 10) SELECT SUM(o.total) FROM orders o JOIN big ON big.id = o.id")
# a derived table with its own WITH keeps the key of the table it reads, unless a CTE of
# that name hides the table
derived_with = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (WITH m AS (SELECT 10 AS n) SELECT id, total FROM orders WHERE total > (SELECT n FROM m)) big ON big.id = o.id")
# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per big row"
derived_with_no_key = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (WITH m AS (SELECT 10 AS n) SELECT id, order_id FROM order_items WHERE amount > (SELECT n FROM m)) big ON big.order_id = o.id")
# error: [unproven-join] "the join of orders and big matches no primary or unique key"
derived_shadowed = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (WITH codes AS (SELECT o2.code, o2.total FROM orders o2) SELECT code, total FROM codes) big ON big.code = o.code")

# Keys
a = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN codes k ON k.code = o.code")
b = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN indexed k ON k.code = o.code")
c = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN added k ON k.code = o.code")
d = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN rates r ON r.code = o.code AND r.day = 3")

# error: [unproven-join] "the join of orders and partial matches no primary or unique key"
a2 = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN partial k ON k.code = o.code")
# error: [unproven-join] "the join of orders and dropped matches no primary or unique key"
b2 = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN dropped k ON k.code = o.code")
# error: [unproven-join] "the join of orders and rates matches no primary or unique key"
c2 = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN rates r ON r.code = o.code")
# error: [unproven-join] "the join of orders and code_labels matches no primary or unique key"
d2 = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN code_labels v ON v.code = o.code")

# error: [unproven-join] "the join of a and b matches no primary or unique key"
q = SQL[tuple[float]]("--sql\nSELECT SUM(a.total) FROM orders a JOIN orders b ON b.code = a.code")

on = SQL[tuple[float]](
    "--sql\nSELECT SUM(o.total) FROM orders o JOIN order_items i ON i.order_id = o.id"
    " AND i.id = (SELECT max(i2.id) FROM order_items i2 WHERE i2.order_id = o.id)"
)
where = SQL[tuple[float]](
    "--sql\nSELECT SUM(o.total) FROM orders o JOIN order_items i ON i.order_id = o.id"
    " WHERE (SELECT max(i2.id) FROM order_items i2 WHERE i2.order_id = o.id) = i.id"
)

# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per order_items row"
own = SQL[tuple[float]](
    "--sql\nSELECT SUM(o.total) FROM orders o JOIN order_items i ON i.order_id = o.id"
    " AND i.id = (SELECT max(i2.id) FROM order_items i2 WHERE i2.order_id = i.order_id)"
)
# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per order_items row"
unqualified = SQL[tuple[float]](
    "--sql\nSELECT SUM(o.total) FROM orders o JOIN order_items i ON i.order_id = o.id"
    " AND i.id = (SELECT max(id) FROM order_items i2 WHERE i2.order_id = o.id)"
)

# Chasm
# error: [chasm-join] "orders joins order_items and payments one-to-many, so each row of one repeats once per row of the other"
# error: [fanout-aggregate] "SUM(i.amount) aggregates order_items, whose rows repeat once per payments row"
# error: [fanout-aggregate] "SUM(p.amount) aggregates payments, whose rows repeat once per order_items row"
q = SQL[tuple[int, float, float]]("--sql\nSELECT o.id, SUM(i.amount), SUM(p.amount) FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id GROUP BY o.id")

plain = SQL[tuple[int, float]]("--sql\nSELECT o.id, i.amount FROM orders o JOIN order_items i ON i.order_id = o.id JOIN payments p ON p.order_id = o.id")

# Rarer join and key shapes
a = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN payments p USING (id)")
b = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN order_items i USING (nope)")
c = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT 1 AS id) USING (id)")
d = SQL[tuple[int, float]]("--sql\nSELECT o.id, SUM(i.amount) FROM orders o JOIN order_items i ON (i.order_id = o.id AND i.amount > 0) GROUP BY ALL")
e = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT order_id FROM payments GROUP BY ALL) p ON p.order_id = o.id")
f = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT DISTINCT ON (order_id) order_id, amount FROM payments) p ON p.order_id = o.id")
g = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT order_id FROM payments GROUP BY ROLLUP (order_id)) p ON p.order_id = o.id")
h = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT a.order_id FROM payments a, tags b) p ON p.order_id = o.id")
i = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT p.order_id FROM payments p GROUP BY order_id) q ON q.order_id = o.id")
j = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT order_id FROM payments GROUP BY 'x', order_id) p ON p.order_id = o.id")
k = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN codes c ON c.code = upper('x')")
# error: [fanout-aggregate] "SUM(o.total + (SELECT max(amount) FROM payments)) aggregates orders, whose rows repeat once per order_items row"
l = SQL[tuple[float]]("--sql\nSELECT SUM(o.total + (SELECT max(amount) FROM payments)) FROM orders o JOIN order_items i ON i.order_id = o.id")
m = SQL[tuple[float]]("--sql\nSELECT SUM(p.amount) FROM orders o JOIN (SELECT order_id, 1 AS amount FROM payments) p ON p.order_id = o.id")
# error: [unused-cte] "CTE `x` is never read"
n = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (WITH x AS (SELECT 1) SELECT order_id FROM payments GROUP BY order_id) p ON p.order_id = o.id")
r = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT * FROM payments) p ON p.order_id = o.id")
s = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT order_id FROM (SELECT order_id FROM payments) z) p ON p.order_id = o.id")
t = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT o2.id FROM orders o2 JOIN payments x ON x.order_id = o2.id) p ON p.id = o.id")
# error: [unproven-join] "the join of orders and p matches no primary or unique key, so how often it repeats their rows is unknown"
u = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT code FROM code_labels) p ON p.code = o.code")
v = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT p2.id, p2.order_id FROM payments p2) p ON p.id = o.id")
w = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT order_id AS oid FROM payments GROUP BY oid) p ON p.oid = o.id")
x = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT DISTINCT ON (order_id) * FROM payments) p ON p.order_id = o.id")
# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per order_items row"
y = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM (orders o JOIN order_items i ON i.order_id = o.id)")
# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per order_items row"
z = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM customers c JOIN (orders o JOIN order_items i ON i.order_id = o.id) ON o.customer_id = c.id")
# error: [foreign-key-mismatch] "order_items.order_id references orders.id, not payments.id"
outer = SQL[tuple[int, float]]("--sql\nSELECT o.id, (SELECT SUM(o.total + i.amount) FROM order_items i JOIN payments p ON p.id = i.order_id) FROM orders o")
```

## TPC-H

```toml
[tool.sqlty]
schema = "tpch.sql"

[tool.sqlty.rules]
stale-type = "ignore"
narrow-type = "ignore"
nullable-mismatch = "ignore"
```

`tpch.sql`:

```sql
CREATE TABLE customer (c_custkey INTEGER PRIMARY KEY, c_name TEXT NOT NULL, c_mktsegment TEXT NOT NULL);
CREATE TABLE orders (o_orderkey INTEGER PRIMARY KEY, o_custkey INTEGER NOT NULL REFERENCES customer, o_totalprice NUMERIC NOT NULL, o_orderdate DATE NOT NULL);
CREATE TABLE lineitem (
    l_orderkey INTEGER NOT NULL REFERENCES orders,
    l_linenumber INTEGER NOT NULL,
    l_extendedprice NUMERIC NOT NULL,
    l_discount NUMERIC NOT NULL,
    PRIMARY KEY (l_orderkey, l_linenumber)
);
```

```python
from sqlty import SQL

# Q3 sums line items per order, which repeats nothing
q3 = SQL[tuple[int, float]]("""--sql
SELECT l_orderkey, SUM(l_extendedprice * (1 - l_discount)) AS revenue
FROM customer, orders, lineitem
WHERE c_mktsegment = 'BUILDING'
  AND c_custkey = o_custkey
  AND l_orderkey = o_orderkey
GROUP BY l_orderkey""")

# summing the order total next to its line items counts it once per line
# error: [fanout-aggregate] "SUM(o_totalprice) aggregates orders, whose rows repeat once per lineitem row"
q = SQL[tuple[str, float, float]]("""--sql
SELECT c_mktsegment, SUM(o_totalprice), SUM(l_extendedprice)
FROM customer
JOIN orders ON o_custkey = c_custkey
JOIN lineitem ON l_orderkey = o_orderkey
GROUP BY c_mktsegment""")
```
