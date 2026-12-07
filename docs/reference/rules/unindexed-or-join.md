---
order: 482
group: "query"
severity: "ignore"
fixable: false
summary: "OR in a join condition that no index serves, a nested loop over both tables"
origin: "SQL"
---

# unindexed-or-join

Default severity: **ignore**

## What it does

Reports a PostgreSQL join condition `A OR B` between two tables when, for each table that
could be the inner side of a nested loop, some branch names no column of it that an index
holds, and no equality beside the `OR` lets PostgreSQL hash the join.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
unindexed-or-join = "warn"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER, ref TEXT);
CREATE INDEX orders_user_id ON orders (user_id);
```

```python
from sqlty import SQL

# error: [unindexed-or-join] "`OR` in this join condition leaves PostgreSQL only a nested loop, and no index of `users` or `orders` serves every branch, so each row is compared with every row of the other table: index a column of each branch, or write one join per branch"
q = SQL[tuple[int, int]]("--sql\nSELECT u.id, o.id FROM users u JOIN orders o ON u.id = o.user_id OR u.name = o.ref")
```

## Why is this bad?

PostgreSQL hashes or merges a join only on an equality that every row must meet, and an `OR`
offers none, so a nested loop is left. With an index on a column of every branch, the inner
side is read by combining those indexes (a `BitmapOr`) once per outer row. Without one, each
outer row reads the whole inner table: the join costs the product of the two table sizes.

## How to fix

Index the missing column on one side, here `CREATE INDEX ON orders (ref)` or
`CREATE INDEX ON users (name)`, or write one join per branch and combine them with `UNION`.

## Configuration

Off by default: the rule trusts the schema files to list every index, and a nested loop over
two small tables costs nothing. Turn it on where they do:

```toml
[tool.sqlty.rules]
unindexed-or-join = "warn"
```

PostgreSQL only. In a `LEFT JOIN` only the joined table can be the inner side, in a
`RIGHT JOIN` only the other. A condition holding a subquery, or naming a table the schema
does not define, a CTE or a derived table, is not judged.
