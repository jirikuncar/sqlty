---
order: 280
group: "names"
severity: "warn"
fixable: false
summary: "Aggregate over rows a one-to-many join repeats"
origin: "SQL"
---

# fanout-aggregate

Default severity: **warn**

## What it does

Reports an aggregate over a table whose rows a one-to-many join repeats.
`SUM`, `AVG`, `COUNT`, `STRING_AGG`, `ARRAY_AGG` and their kin count each
repeated row again.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY, segment TEXT NOT NULL);
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers, total NUMERIC NOT NULL);
CREATE TABLE order_items (id INTEGER PRIMARY KEY, order_id INTEGER NOT NULL REFERENCES orders, amount NUMERIC NOT NULL);
```

```python
import decimal

from sqlty import SQL

# error: [fanout-aggregate] "AVG(o.total) aggregates orders, whose rows repeat once per order_items row"
query = SQL[tuple[str, decimal.Decimal, decimal.Decimal]]("""--sql
SELECT c.segment, AVG(o.total), SUM(i.amount)
FROM orders o
JOIN customers c ON c.id = o.customer_id
JOIN order_items i ON i.order_id = o.id
GROUP BY c.segment""")
```

`SUM(i.amount)` is not reported: each item joins one order and one customer,
so items are not repeated.

## Why is this bad?

Joining `orders` to `order_items` repeats each order once per item, so
`AVG(o.total)` weighs an order by its number of items. The query is valid SQL,
every column types, and the result is wrong.

## How to fix

Aggregate each table at its own grain before joining: sum the items per order
in a CTE, then join one row per order.

```python
from decimal import Decimal

from sqlty import SQL

# error:
query = SQL[tuple[str, Decimal | None, Decimal | None]]("""--sql
WITH items AS (
    SELECT order_id, SUM(amount) AS amount FROM order_items GROUP BY order_id
)
SELECT c.segment, AVG(o.total), SUM(i.amount)
FROM orders o
JOIN customers c ON c.id = o.customer_id
JOIN items i ON i.order_id = o.id
GROUP BY c.segment""")
```

## How SQLTy decides

A join is to-one toward a table when its conditions equate, or fix to a constant, every column of
one of the table's keys: the primary key, a `UNIQUE` constraint or a unique index without `WHERE`.
An equality of rows, such as `(s.team_id, s.member_id) = (m.team_id, m.id)`, is read as the
equalities of its columns. A scalar subquery whose columns are all qualified, none by that table,
is a constant here: the "latest child" pattern
`i.id = (SELECT max(i2.id) FROM order_items i2 WHERE i2.order_id = o.id)`. A key column is also
matched by an expression over the other tables of the join, such as
`d.hash = coalesce(u.name, %(fallback)s)`: it has one value per joined row, unless it calls a
built-in volatile function, such as `random()` or `uuid()`. A function the schema creates is taken
to return the same value for the same row. Inside a subquery, its columns too must be qualified. The
tables that match a key may be several, when a row of the first table joins one row of each.
The `GROUP BY` or `DISTINCT`
columns of a CTE or derived table are its key, and so is the key of the one
table it selects from, when it selects it.

A CTE or derived table with one row at most, such as one with `LIMIT 1` or an aggregate without
`GROUP BY`, matches every join. A `LATERAL` one has one row at most for each row of the tables it
reads, also when it selects from a table, or a subquery over one, whose key is fixed to their
columns, as in `WHERE t.user_id = u.id`: it is to-one from those tables, and its rows repeat when
theirs do.

A `LATERAL` side that selects a key of one of its tables, and equates that table's columns with a key
of an outer table, such as `(SELECT x.id FROM members x WHERE x.team_id = t.id)`, is to-one toward
the outer table. Its other tables must be to-one from the first, such as a parent it looks up, and
the outer tables it reads to-one from the outer table. A table joined on the key the side selects
then reaches what is to-one from the outer table. A `LEFT JOIN` that matches the side in its own
`ON` does not tie the earlier tables: it keeps their rows where the side is `NULL`.

Such a side also repeats the rows of the outer table, as a plain `JOIN` of the table it selects from
does, whether it selects a key or not. SQLTy does not report it when it has one row at most, also
when a key equals an expression over the outer tables, when it uses `DISTINCT`, `GROUP BY`, `WITH`, or
a `NATURAL`, `RIGHT`, `FULL` or parenthesized join, or when a condition outside it, such as
`cur.id = m.id`, binds one of its columns to a constant or to a table that the aggregated one is
to-one toward.

A table's rows repeat when a table it reaches through to-one joins is joined to
another one whose key the join does not match, but whose own join matches the
first table's key with columns or constants: a parent joined to its children. An expression
on that side proves nothing, because `a.code = b.id::text` may still pair each row with one. A join that matches no key
on either side repeats nothing here; [`unproven-join`](unproven-join.md)
reports it.

`MIN`, `MAX`, `BOOL_AND`, `BOOL_OR` and `DISTINCT` aggregates such as
`COUNT(DISTINCT o.id)` give the same result over repeated rows and are not
reported. Neither is `AVG` when the `GROUP BY` covers a key of the repeated table:
each group then holds copies of one row, and their average is its value. Nor is
`COUNT(*)`, which counts the joined rows;
[`chasm-join`](chasm-join.md) reports a query where every table repeats.

## Configuration

A warning by default: the SQL runs, and SQLTy only knows the keys the schema
declares. Make it fail CI:

```toml
[tool.sqlty.rules]
fanout-aggregate = "error"
```

Needs a [schema](../../guide/schema-inference.md) with primary or
unique keys. Judged in the `postgres`, `mysql` and `sqlite` dialects.
