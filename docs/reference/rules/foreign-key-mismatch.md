---
order: 315
group: "names"
severity: "warn"
fixable: false
summary: "Foreign key column compared with a column it does not reference"
origin: "SQL"
---

# foreign-key-mismatch

Default severity: **warn**

## What it does

Reports a foreign key column compared with a column it does not reference.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE customers (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE products (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE orders (id INTEGER PRIMARY KEY, customer_id INTEGER NOT NULL REFERENCES customers);
CREATE TABLE warehouses (region TEXT, code TEXT, PRIMARY KEY (region, code));
CREATE TABLE stock (
    region TEXT NOT NULL,
    code TEXT NOT NULL,
    FOREIGN KEY (region, code) REFERENCES warehouses (region, code)
);
```

```python
from sqlty import SQL

# error: [foreign-key-mismatch] "orders.customer_id references customers.id, not products.id"
query = SQL[tuple[str, int]]("""--sql
SELECT p.name, o.id
FROM orders o
JOIN products p ON p.id = o.customer_id""")
```

A foreign key column may be compared with:

- the column it references,
- the same column of another row, as in a self-join,
- a column holding the same keys: one referencing the same column, or reaching it
  through a chain of foreign keys (of several on one column, the one with the fewest columns),
- a column of the same name that is no key by itself, as in a log or audit table, or the
  tenant column of a composite key. A column named `id` names a row of its own table, so one
  in a composite key is no such column.

The columns of a composite foreign key are compared with their referenced columns
of one row, all of them. Once one row holds the whole key, other rows of that table in the
same query may be compared with part of it. A key column and its referenced column equal to the same
constant or parameter, as a tenant id often is, count as compared:

```python
from sqlty import SQL

# error: [foreign-key-mismatch] "stock (region, code) references warehouses (region, code), compared with w on region only"
query = SQL[tuple[str]]("""--sql
SELECT w.code
FROM stock s
JOIN warehouses w ON w.region = s.region""")
```

Comparisons are read in `ON`, `USING`, `WHERE` and `HAVING`: `=`, `<>`, row
values such as `(a, b) = (c, d)`, `IN` lists and `IN` subqueries. Each `OR`
branch and `IN` list item is judged with the terms `AND` joins it to.
Comparisons inside `EXISTS` and other subqueries of a condition are judged with
that subquery. A correlated subquery also counts up to 64 `=` terms `AND` joins at
the top of the enclosing queries' `WHERE`, `HAVING` and inner joins' `ON`; a
`LATERAL` one, those of the inner joins' `ON` before it. The `ON` of an outer join does
not hold for the rows it leaves unmatched, so its terms count only for the comparisons in
it, for those of a row it joins, and where a term such as `t.id IS NOT NULL` or
`t.id = 1` in `ON`, `WHERE` or `HAVING` proves the match. A subquery or an aggregate such as
`count(t.id) > 0` proves none. `IS NOT DISTINCT FROM` reads as `=` and a cast column as the column;
`= ANY (...)` is not read.

## Why is this bad?

Every id is an integer, so the query type-checks and returns rows: products
whose id happens to match a customer's. The mistake shows up as wrong data, not
as an error.

## How to fix

Compare the column with the one it references: `JOIN customers c ON c.id = o.customer_id`,
and every column of a composite key: `ON w.region = s.region AND w.code = s.code`.

## Configuration

Needs a [schema](../../guide/schema-inference.md) with foreign keys. Every
declared key counts, `DEFERRABLE`, `NOT VALID` and `NOT ENFORCED` ones included; MySQL tables of
an engine other than InnoDB have none. A key whose referenced table or column was
renamed by `ALTER TABLE` is not judged. Columns of views, CTEs and derived tables
are not judged. [`entity-mismatch`](entity-mismatch.md) also compares primary keys with each
other; a comparison this rule reports, it leaves out.
