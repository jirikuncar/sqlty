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

## A placeholder is quoted as it is written

```python
from sqlty import SQL

# error: [fanout-aggregate] "sum(o.total * %s) aggregates orders, whose rows repeat once per order_items row"
q = SQL[tuple[float]]("--sql\nSELECT sum(o.total * %s) FROM orders o JOIN order_items i ON i.order_id = o.id")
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
j = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT order_id FROM payments GROUP BY 'x'::text, order_id) p ON p.order_id = o.id")
k = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN codes c ON c.code = upper('x')")
# error: [fanout-aggregate] "SUM(o.total + (SELECT max(amount) FROM payments)) aggregates orders, whose rows repeat once per order_items row"
l = SQL[tuple[float]]("--sql\nSELECT SUM(o.total + (SELECT max(amount) FROM payments)) FROM orders o JOIN order_items i ON i.order_id = o.id")
m = SQL[tuple[float]]("--sql\nSELECT SUM(p.amount) FROM orders o JOIN (SELECT order_id, 1 AS amount FROM payments) p ON p.order_id = o.id")
# error: [unused-cte] "CTE `x` is never read"
n = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (WITH x AS (SELECT 1) SELECT order_id FROM payments GROUP BY order_id) p ON p.order_id = o.id")
# error: [select-star] "FROM (SELECT *) p used — expand to explicit column list"
r = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT * FROM payments) p ON p.order_id = o.id")
s = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT order_id FROM (SELECT order_id FROM payments) z) p ON p.order_id = o.id")
t = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT o2.id FROM orders o2 JOIN payments x ON x.order_id = o2.id) p ON p.id = o.id")
# error: [unproven-join] "the join of orders and p matches no primary or unique key, so how often it repeats their rows is unknown"
u = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT code FROM code_labels) p ON p.code = o.code")
v = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT p2.id, p2.order_id FROM payments p2) p ON p.id = o.id")
w = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT order_id AS oid FROM payments GROUP BY oid) p ON p.oid = o.id")
# error: [select-star] "FROM (SELECT *) p used — expand to explicit column list"
x = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM orders o JOIN (SELECT DISTINCT ON (order_id) * FROM payments) p ON p.order_id = o.id")
# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per order_items row"
y = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM (orders o JOIN order_items i ON i.order_id = o.id)")
# error: [fanout-aggregate] "SUM(o.total) aggregates orders, whose rows repeat once per order_items row"
z = SQL[tuple[float]]("--sql\nSELECT SUM(o.total) FROM customers c JOIN (orders o JOIN order_items i ON i.order_id = o.id) ON o.customer_id = c.id")
# error: [foreign-key-mismatch] "order_items.order_id references orders.id, not payments.id"
outer = SQL[tuple[int, float]]("--sql\nSELECT o.id, (SELECT SUM(o.total + i.amount) FROM order_items i JOIN payments p ON p.id = i.order_id) FROM orders o")
```

## Key columns matched by an expression

An expression over the other tables of the join has one value per joined row, so it matches
a key column as a column or a constant does. It must read no column of the table whose key it
matches, and call no function known to be volatile. A key matched by several tables is matched
when a row of the aggregated table joins one row of each.

An expression only shows that a join is to-one, never that it repeats rows: `text_ids.id =
o.id::text` pairs rows one to one, and no key says so.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.rules]
stale-type = "ignore"
narrow-type = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE teams (id INTEGER PRIMARY KEY, label TEXT NOT NULL, seats INTEGER NOT NULL);
CREATE TABLE users (id INTEGER PRIMARY KEY, team_id INTEGER NOT NULL REFERENCES teams, name TEXT);
CREATE TABLE deliveries (user_id INTEGER NOT NULL, hash TEXT NOT NULL, cost INTEGER NOT NULL, PRIMARY KEY (user_id, hash));
CREATE TABLE text_ids (id TEXT PRIMARY KEY, cost INTEGER NOT NULL);
CREATE TABLE notes (id INTEGER PRIMARY KEY, text_id TEXT NOT NULL REFERENCES text_ids);
CREATE FUNCTION digest_of(value TEXT) RETURNS TEXT LANGUAGE sql AS $$ SELECT md5(value) $$;
```

```python
from sqlty import SQL

# error:
one_table = SQL[tuple[int, int]]("--sql\nSELECT u.id, count(u.id) FROM users u LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(u.name, %(fallback)s) GROUP BY u.id")
flipped = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND u.name || 'x' = d.hash")
in_where = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u, deliveries d WHERE d.user_id = u.id AND d.hash = lower(name)")
constants = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND d.hash = lower(%(hash)s)")
user_function = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND d.hash = digest_of(u.name)")
subquery = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(u.name, (SELECT max(d2.hash) FROM deliveries d2 WHERE d2.user_id = u.id))")
two_tables = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN teams t ON t.id = u.team_id JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(u.name, t.label)")
two_columns = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN teams t ON t.id = u.team_id JOIN deliveries d ON d.user_id = u.id AND d.hash = t.label")
enclosing = SQL[tuple[int | None]]("--sql\nSELECT (SELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND d.hash = lower(o.hash)) FROM deliveries o")
injective = SQL[tuple[int]]("--sql\nSELECT sum(x.cost) FROM users u JOIN text_ids x ON x.id = u.id::text")
```

```python
from sqlty import SQL

# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
own_column = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(u.name, d.hash)")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
own_in_subquery = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(u.name, (SELECT max(x.id) FROM text_ids x WHERE x.cost = d.cost))")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
unjoined = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id JOIN (SELECT name FROM users) o ON d.hash = lower(o.name)")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
fixed_outer = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id JOIN (SELECT name FROM users) o ON d.hash = coalesce(u.name, o.name) WHERE u.id = 5")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
own_row = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND d.hash = md5(to_jsonb(d.*)::text)")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
volatile = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND d.hash = random()::text")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
part_of_key = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND d.cost = coalesce(u.team_id, 0)")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
not_equal = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN deliveries d ON d.user_id = u.id AND d.hash > coalesce(u.name, 'a')")
# error: [fanout-aggregate] "sum(t.seats) aggregates teams, whose rows repeat once per users row"
other_table_repeats = SQL[tuple[int]]("--sql\nSELECT sum(t.seats) FROM teams t JOIN users u ON u.team_id = t.id JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(u.name, t.label)")

# users reach text_ids to-one, whose rows notes repeat
# error: [fanout-aggregate] "sum(u.team_id) aggregates users, whose rows repeat once per notes row"
beyond = SQL[tuple[int]]("--sql\nSELECT sum(u.team_id) FROM users u JOIN text_ids x ON x.id = lower(u.name) JOIN notes n ON n.text_id = x.id")
```

## Sides with one row at most

A CTE or derived table with one row at most matches every join. A `LATERAL` one has one row at
most for each row of the tables it reads: it is to-one from them, and its rows repeat with theirs.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.rules]
unproven-join = "ignore"
stale-type = "ignore"
narrow-type = "ignore"
nullable-mismatch = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE teams (id INTEGER PRIMARY KEY, seats INTEGER NOT NULL);
CREATE TABLE users (id INTEGER PRIMARY KEY, team_id INTEGER NOT NULL REFERENCES teams);
CREATE TABLE targets (user_id INTEGER PRIMARY KEY, hash TEXT, cost INTEGER NOT NULL);
CREATE TABLE deliveries (user_id INTEGER NOT NULL, hash TEXT NOT NULL, PRIMARY KEY (user_id, hash));
```

```python
from sqlty import SQL

# error:
limited = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT t.hash FROM targets t WHERE t.user_id = u.id ORDER BY t.hash LIMIT 1) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
fetched = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT t.hash FROM targets t WHERE t.user_id = u.id FETCH FIRST 1 ROW ONLY) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
aggregated = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT max(t.hash) AS hash FROM targets t WHERE t.user_id = u.id) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
key_fixed = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT t.hash FROM targets t WHERE t.user_id = u.id) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
key_fixed_unqualified = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT hash FROM targets WHERE user_id = id) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
key_fixed_deeper = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT z.hash FROM (SELECT hash FROM targets WHERE user_id = u.id) z) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
key_fixed_joined = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT z.hash FROM (SELECT hash FROM targets WHERE user_id = u.id) z JOIN teams g ON g.id = u.team_id) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
column = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u JOIN LATERAL (SELECT hash FROM targets WHERE user_id = u.id LIMIT 1) t ON true JOIN deliveries d ON d.user_id = u.id AND d.hash = t.hash")
not_lateral = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN (SELECT hash FROM targets LIMIT 1) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
cte = SQL[tuple[int]]("--sql\nWITH t AS (SELECT hash FROM targets LIMIT 1) SELECT count(u.id) FROM users u CROSS JOIN t LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
chained = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u CROSS JOIN LATERAL (SELECT hash FROM targets WHERE user_id = u.id LIMIT 1) s CROSS JOIN LATERAL (SELECT lower(s.hash) AS hash) t LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")

# one row for each user, not one row for all of them
own_total = SQL[tuple[int | None]]("--sql\nSELECT sum(t.cost) FROM users u CROSS JOIN LATERAL (SELECT max(x.cost) AS cost FROM targets x WHERE x.user_id = u.id) t")
average = SQL[tuple[int, float | None]]("--sql\nSELECT u.id, avg(t.cost) FROM users u CROSS JOIN LATERAL (SELECT max(x.cost) AS cost FROM targets x WHERE x.user_id = u.id) t JOIN deliveries d ON d.user_id = u.id GROUP BY u.id")
average_chained = SQL[tuple[int, float | None]]("--sql\nSELECT u.id, avg(t.cost) FROM users u CROSS JOIN LATERAL (SELECT max(x.cost) AS top FROM targets x WHERE x.user_id = u.id) s CROSS JOIN LATERAL (SELECT max(y.cost) AS cost FROM targets y WHERE y.cost < s.top) t JOIN deliveries d ON d.user_id = u.id GROUP BY u.id")

# the join says nothing of how often a latest child is found
latest_child = SQL[tuple[int | None]]("--sql\nSELECT sum(x.cost) FROM users u CROSS JOIN LATERAL (SELECT z.user_id AS latest FROM targets z WHERE z.cost > u.id ORDER BY z.cost DESC LIMIT 1) t JOIN targets x ON x.user_id = t.latest")
largest_child = SQL[tuple[int | None]]("--sql\nSELECT sum(x.cost) FROM users u CROSS JOIN LATERAL (SELECT max(z.user_id) AS latest FROM targets z WHERE z.cost > u.id) t JOIN targets x ON x.user_id = t.latest")
```

```python
from sqlty import SQL

# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
any_target = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT t.hash FROM targets t) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
two_rows = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT t.hash FROM targets t WHERE t.cost = u.id LIMIT 2) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
two_rows_deeper = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT z.hash FROM (SELECT hash FROM targets WHERE cost = u.id) z) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
no_key = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT t.hash FROM targets t WHERE t.cost = u.id) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")
# error: [fanout-aggregate] "count(u.id) aggregates users, whose rows repeat once per deliveries row"
with_ties = SQL[tuple[int]]("--sql\nSELECT count(u.id) FROM users u LEFT JOIN LATERAL (SELECT t.hash FROM targets t ORDER BY t.cost FETCH FIRST 1 ROW WITH TIES) t ON true LEFT JOIN deliveries d ON d.user_id = u.id AND d.hash = coalesce(t.hash, %(fallback)s)")

# the side has one row for each user, and a team meets every user
# error: [fanout-aggregate] "count(g.id) aggregates teams, whose rows repeat once per deliveries row"
other_table = SQL[tuple[int]]("--sql\nSELECT count(g.id) FROM teams g CROSS JOIN users u CROSS JOIN LATERAL (SELECT hash FROM targets WHERE user_id = u.id LIMIT 1) t JOIN deliveries d ON d.user_id = g.id AND d.hash = t.hash")
# error: [fanout-aggregate] "count(g.id) aggregates teams, whose rows repeat once per deliveries row"
whole_row = SQL[tuple[int]]("--sql\nSELECT count(g.id) FROM teams g CROSS JOIN users u CROSS JOIN LATERAL (SELECT to_jsonb(u)::text AS hash LIMIT 1) t JOIN deliveries d ON d.user_id = g.id AND d.hash = t.hash")
# error: [fanout-aggregate] "count(g.id) aggregates teams, whose rows repeat once per deliveries row"
whole_row_star = SQL[tuple[int]]("--sql\nSELECT count(g.id) FROM teams g CROSS JOIN users u CROSS JOIN LATERAL (SELECT to_jsonb(u.*)::text AS hash LIMIT 1) t JOIN deliveries d ON d.user_id = g.id AND d.hash = t.hash")

# what repeats the users repeats the side
# error: [fanout-aggregate] "sum(t.cost) aggregates t, whose rows repeat once per deliveries row"
side_repeats = SQL[tuple[int | None]]("--sql\nSELECT sum(t.cost) FROM users u CROSS JOIN LATERAL (SELECT max(x.cost) AS cost FROM targets x WHERE x.user_id = u.id) t JOIN deliveries d ON d.user_id = u.id")
# error: [fanout-aggregate] "sum(t.cost) aggregates t, whose rows repeat once per deliveries row"
shared_column = SQL[tuple[int | None]]("--sql\nSELECT sum(t.cost) FROM users u JOIN deliveries d ON d.user_id = u.id CROSS JOIN LATERAL (SELECT max(cost) AS cost FROM targets WHERE user_id = u.id) t")
# error: [fanout-aggregate] "sum(t.cost) aggregates t, whose rows repeat once per deliveries row"
shared_alias = SQL[tuple[int | None]]("--sql\nSELECT sum(t.cost) FROM users u JOIN deliveries d ON d.user_id = u.id CROSS JOIN LATERAL (SELECT max(d.cost) AS cost FROM targets d WHERE d.user_id = u.id) t")
# error: [fanout-aggregate] "sum(t.cost) aggregates t, whose rows repeat once per users row"
reads_nothing = SQL[tuple[int | None]]("--sql\nSELECT sum(t.cost) FROM users u CROSS JOIN LATERAL (SELECT max(cost) AS cost FROM targets) t")
```

## Sides read through rows and other sides

An equality of rows is the equalities of their columns. A `LATERAL` side that
selects a key, and equates that table's columns with the key of an outer table, is to-one toward the
outer table.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"

[tool.sqlty.rules]
unproven-join = "ignore"
```

`schema.sql`:

```sql
CREATE TABLE teams (id INTEGER PRIMARY KEY);
CREATE TABLE settings (team_id INTEGER PRIMARY KEY REFERENCES teams, revision INTEGER NOT NULL);
CREATE TABLE members (id INTEGER PRIMARY KEY, team_id INTEGER NOT NULL REFERENCES teams, UNIQUE (team_id, id));
CREATE TABLE states (team_id INTEGER NOT NULL, member_id INTEGER NOT NULL, note TEXT, PRIMARY KEY (team_id, member_id), FOREIGN KEY (team_id, member_id) REFERENCES members (team_id, id));
CREATE TABLE targets (id INTEGER PRIMARY KEY, member_id INTEGER NOT NULL REFERENCES members, revision INTEGER NOT NULL, hash TEXT NOT NULL);
CREATE TABLE ranks (member_id INTEGER NOT NULL REFERENCES members, team_id INTEGER NOT NULL REFERENCES teams, PRIMARY KEY (member_id, team_id));
CREATE TABLE deliveries (member_id INTEGER NOT NULL REFERENCES members, hash TEXT NOT NULL, PRIMARY KEY (member_id, hash));
CREATE TABLE marks (target_id INTEGER NOT NULL REFERENCES targets, revision INTEGER NOT NULL, PRIMARY KEY (target_id, revision));
CREATE TABLE rank_notes (id INTEGER PRIMARY KEY, member_id INTEGER NOT NULL, team_id INTEGER NOT NULL, FOREIGN KEY (member_id, team_id) REFERENCES ranks (member_id, team_id));
CREATE TABLE scores (member_id INTEGER NOT NULL REFERENCES members, team_id INTEGER NOT NULL REFERENCES teams, revision INTEGER NOT NULL, PRIMARY KEY (member_id, team_id, revision));
```

```python
from sqlty import SQL

# error:
row_join = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM members m LEFT JOIN states s ON (s.team_id, s.member_id) = (m.team_id, m.id) LEFT JOIN LATERAL (SELECT x.hash FROM targets x WHERE x.member_id = m.id AND s.note IS NOT NULL ORDER BY x.id LIMIT 1) l ON true LEFT JOIN deliveries d ON d.member_id = m.id AND d.hash = l.hash")
row_function = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM members m LEFT JOIN deliveries d ON (d.member_id, d.hash) = ROW(m.id, 'a')")
row_in_side = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM members m LEFT JOIN LATERAL (SELECT s.note FROM states s WHERE (s.team_id, s.member_id) = (m.team_id, m.id)) l ON true LEFT JOIN deliveries d ON d.member_id = m.id AND d.hash = l.note")
row_key = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM members m LEFT JOIN LATERAL (SELECT x.hash FROM targets x WHERE x.member_id = m.id LIMIT 1) l ON true LEFT JOIN deliveries d ON (d.member_id, d.hash) = (m.id, l.hash)")
reads_team = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t LEFT JOIN settings c ON c.team_id = t.id LEFT JOIN LATERAL (SELECT x.id FROM members x WHERE x.team_id = t.id) cur ON true LEFT JOIN members m ON m.id = cur.id LEFT JOIN LATERAL (SELECT g.hash FROM targets g WHERE g.member_id = m.id AND g.revision >= c.revision ORDER BY g.id LIMIT 1) l ON true LEFT JOIN deliveries d ON d.member_id = m.id AND d.hash = l.hash")
```

```python
from sqlty import SQL

# the side looks up a parent, which repeats no member
# error:
parent = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM settings c JOIN teams t ON t.id = c.team_id CROSS JOIN LATERAL (SELECT x.id FROM members x JOIN teams g ON g.id = x.team_id WHERE x.team_id = t.id) cur JOIN members m ON m.id = cur.id JOIN ranks r ON r.member_id = m.id AND r.team_id = t.id")

# each target has one rank, so neither repeats the other
no_chasm = SQL[tuple[int]]("--sql\nSELECT count(cur.id) FROM teams t CROSS JOIN LATERAL (SELECT x.id, x.member_id FROM targets x WHERE x.revision = t.id) cur JOIN members m ON m.id = cur.member_id JOIN ranks r ON r.member_id = m.id AND r.team_id = t.id")
```

```python
from sqlty import SQL

# error: [fanout-aggregate] "count(cur.b) aggregates cur, whose rows repeat once per marks row"
grown = SQL[tuple[int]]("--sql\nSELECT count(cur.b) FROM settings c CROSS JOIN LATERAL (SELECT x.id AS k, x.id AS b FROM members x WHERE x.team_id = c.team_id) cur JOIN targets g ON g.revision = cur.k JOIN marks k ON k.target_id = g.id AND k.revision = c.revision")
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per ranks row"
optional = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM members m JOIN ranks r ON r.member_id = m.id JOIN teams t ON t.id = r.team_id LEFT JOIN LATERAL (SELECT x.id FROM members x WHERE x.team_id = t.id) cur ON cur.id = m.id")
# error: [fanout-aggregate] "count(m.id) aggregates m, whose rows repeat once per y row"
beyond = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t CROSS JOIN LATERAL (SELECT x.id FROM members x WHERE x.team_id = t.id) cur JOIN members m ON m.id = cur.id JOIN scores r ON r.member_id = m.id AND r.team_id = t.id AND r.revision = t.id JOIN settings c ON c.revision = r.revision JOIN members y ON y.team_id = c.team_id")
# error: [fanout-aggregate] "count(m.id) aggregates targets, whose rows repeat once per marks row"
grouped_side = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t CROSS JOIN LATERAL (SELECT k.revision FROM marks k WHERE k.target_id > t.id GROUP BY k.revision) g CROSS JOIN LATERAL (SELECT x.id FROM targets x WHERE x.revision = g.revision) cur JOIN targets m ON m.id = cur.id JOIN marks r ON r.target_id = m.id AND r.revision = g.revision")
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per rank_notes row"
notes = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t CROSS JOIN LATERAL (SELECT x.id FROM members x WHERE x.team_id = t.id) cur JOIN members m ON m.id = cur.id JOIN ranks r ON r.member_id = m.id AND r.team_id = t.id JOIN rank_notes n ON n.member_id = r.member_id AND n.team_id = r.team_id")
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per scores row"
revisions = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t CROSS JOIN settings c CROSS JOIN LATERAL (SELECT x.id, c.revision FROM members x WHERE x.team_id = t.id) cur JOIN members m ON m.id = cur.id JOIN scores r ON r.member_id = cur.id AND r.team_id = t.id AND r.revision = cur.revision")
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per ranks row"
child = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t CROSS JOIN LATERAL (SELECT x.id FROM members x JOIN targets g ON g.member_id = x.id WHERE x.team_id = t.id) cur JOIN members m ON m.id = cur.id JOIN ranks r ON r.member_id = m.id AND r.team_id = t.id")
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per ranks row"
unnested = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t CROSS JOIN LATERAL (SELECT x.id, generate_series(1, 2) FROM members x WHERE x.team_id = t.id) cur JOIN members m ON m.id = cur.id JOIN ranks r ON r.member_id = m.id AND r.team_id = t.id")
```

```python
from sqlty import SQL

# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per deliveries row"
row_join_many = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM members m LEFT JOIN states s ON (s.team_id, s.member_id) = (m.team_id, m.id) LEFT JOIN LATERAL (SELECT x.hash FROM targets x WHERE x.member_id = m.id AND s.note IS NOT NULL) l ON true LEFT JOIN deliveries d ON d.member_id = m.id AND d.hash = l.hash")
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per deliveries row"
part_of_row = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM members m JOIN deliveries d ON (d.member_id, 1) = (m.id, 1)")
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per deliveries row"
not_equal = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM members m JOIN deliveries d ON d.member_id = m.id AND (d.hash, 1) > ('a', 1)")
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per deliveries row"
reads_team_many = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t LEFT JOIN settings c ON c.team_id = t.id LEFT JOIN LATERAL (SELECT x.id FROM members x WHERE x.team_id = t.id) cur ON true LEFT JOIN members m ON m.id = cur.id LEFT JOIN LATERAL (SELECT g.hash FROM targets g WHERE g.member_id = m.id AND g.revision >= c.revision) l ON true LEFT JOIN deliveries d ON d.member_id = m.id AND d.hash = l.hash")

# the setting is not the member's, so a member meets the hash of every setting
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per deliveries row"
reads_unrelated = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM settings c CROSS JOIN members m CROSS JOIN LATERAL (SELECT hash FROM targets WHERE revision = c.revision LIMIT 1) l JOIN deliveries d ON d.member_id = m.id AND d.hash = l.hash")

# a member may have joined before many settings
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per ranks row"
not_tied = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM settings c CROSS JOIN LATERAL (SELECT x.id FROM members x WHERE x.id >= c.revision) cur JOIN members m ON m.id = cur.id JOIN ranks r ON r.member_id = m.id AND r.team_id = c.team_id")

# a target's member is not a key of the side, which lists a member once per target
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per ranks row"
not_the_key = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t CROSS JOIN LATERAL (SELECT x.member_id FROM targets x WHERE x.revision = t.id) cur JOIN members m ON m.id = cur.member_id JOIN ranks r ON r.member_id = m.id AND r.team_id = t.id")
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

## Lists read through LATERAL

A `LATERAL` side that lists the rows of a table for each outer row repeats the outer row, as the plain
`JOIN` does.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE teams (id INTEGER PRIMARY KEY);
CREATE TABLE members (id INTEGER PRIMARY KEY, team_id INTEGER NOT NULL REFERENCES teams, age INTEGER NOT NULL);
CREATE TABLE badges (id INTEGER PRIMARY KEY, team_id INTEGER NOT NULL REFERENCES teams);
CREATE TABLE notes (id INTEGER PRIMARY KEY, member_id INTEGER NOT NULL REFERENCES members);
CREATE TABLE titles (team_id INTEGER NOT NULL REFERENCES teams, lang TEXT NOT NULL, title TEXT NOT NULL, PRIMARY KEY (team_id, lang));
```

```python
from sqlty import SQL

# error: [fanout-aggregate] "count(t.id) aggregates teams, whose rows repeat once per members row"
plain = SQL[tuple[int]]("--sql\nSELECT count(t.id) FROM teams t JOIN members m ON m.team_id = t.id")
# error: [fanout-aggregate] "count(t.id) aggregates teams, whose rows repeat once per l row"
listed = SQL[tuple[int]]("--sql\nSELECT count(t.id) FROM teams t CROSS JOIN LATERAL (SELECT m.id FROM members m WHERE m.team_id = t.id) l")
# error: [fanout-aggregate] "count(t.id) aggregates teams, whose rows repeat once per l row"
no_key = SQL[tuple[int]]("--sql\nSELECT count(t.id) FROM teams t LEFT JOIN LATERAL (SELECT m.age FROM members m WHERE m.team_id = t.id LIMIT 5) l ON true")
# error: [fanout-aggregate] "count(l.id) aggregates l, whose rows repeat once per n row"
nested = SQL[tuple[int]]("--sql\nSELECT count(l.id) FROM teams t CROSS JOIN LATERAL (SELECT m.id FROM members m WHERE m.team_id = t.id) l CROSS JOIN LATERAL (SELECT x.id FROM notes x WHERE x.member_id = l.id) n")
# error: [fanout-aggregate] "count(m.id) aggregates members, whose rows repeat once per badges row"
# error: [chasm-join] "teams joins l and badges one-to-many, so each row of one repeats once per row of the other"
child = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t CROSS JOIN LATERAL (SELECT x.id FROM members x WHERE x.team_id = t.id) l JOIN members m ON m.id = l.id JOIN badges b ON b.team_id = t.id")
```

Two lists of one table multiply each other.

```python
from sqlty import SQL

# error: [fanout-aggregate] "count(l.id) aggregates l, whose rows repeat once per b row"
# error: [chasm-join] "teams joins l and b one-to-many, so each row of one repeats once per row of the other"
both = SQL[tuple[int]]("--sql\nSELECT count(l.id) FROM teams t CROSS JOIN LATERAL (SELECT m.id FROM members m WHERE m.team_id = t.id) l CROSS JOIN LATERAL (SELECT x.id FROM badges x WHERE x.team_id = t.id) b")
```

The rows of the list itself do not repeat, and neither do those of a table joined on its key. A side
with one row at most is no list.

```python
from sqlty import SQL

# error:
own = SQL[tuple[int]]("--sql\nSELECT count(l.id) FROM teams t CROSS JOIN LATERAL (SELECT m.id FROM members m WHERE m.team_id = t.id) l")
# error:
joined = SQL[tuple[int]]("--sql\nSELECT count(m.id) FROM teams t CROSS JOIN LATERAL (SELECT x.id FROM members x WHERE x.team_id = t.id) l JOIN members m ON m.id = l.id")
# error:
latest = SQL[tuple[int]]("--sql\nSELECT count(t.id) FROM teams t LEFT JOIN LATERAL (SELECT m.id FROM members m WHERE m.team_id = t.id ORDER BY m.id DESC LIMIT 1) l ON true")
# error:
one_lang = SQL[tuple[int]]("--sql\nSELECT count(t.id) FROM teams t CROSS JOIN LATERAL (SELECT i.lang, i.title FROM titles i WHERE i.team_id = t.id) l WHERE l.lang = 'en'")
# error:
distinct = SQL[tuple[int]]("--sql\nSELECT count(DISTINCT t.id) FROM teams t CROSS JOIN LATERAL (SELECT m.id FROM members m WHERE m.team_id = t.id) l")
# error:
computed = SQL[tuple[int]]("--sql\nSELECT count(t.id) FROM teams t CROSS JOIN LATERAL (SELECT m.id FROM members m WHERE m.team_id = t.id AND m.id = abs(t.id)) l")
# error:
right = SQL[tuple[int]]("--sql\nSELECT count(t.id) FROM teams t CROSS JOIN LATERAL (SELECT m.id FROM members m RIGHT JOIN badges b ON b.id = m.id WHERE m.team_id = t.id AND m.id = t.id) l")
# error:
bound = SQL[tuple[int]]("--sql\nSELECT count(t.id) FROM teams t CROSS JOIN LATERAL (SELECT i.lang, i.title FROM titles i WHERE i.team_id = t.id) l CROSS JOIN LATERAL (SELECT x.title FROM titles x WHERE x.team_id = t.id AND x.title = l.lang LIMIT 1) z")
```

A condition that only repeats the one inside the side does not hide that two branches multiply.

```python
from sqlty import SQL

# error: [chasm-join] "teams joins badges and l one-to-many, so each row of one repeats once per row of the other"
again = SQL[tuple[int]]("--sql\nSELECT count(*) FROM teams t JOIN badges b ON b.team_id = t.id JOIN LATERAL (SELECT x.id, x.team_id FROM members x WHERE x.team_id = t.id) l ON l.team_id = t.id")
```
