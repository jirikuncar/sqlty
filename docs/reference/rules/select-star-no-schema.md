---
order: 120
group: "query"
severity: "error"
fixable: false
summary: "SELECT * with no schema to expand it"
origin: "Python"
---

# select-star-no-schema

Default severity: **error**

## What it does

Flags `SELECT *` when no schema is configured. A star that
[`select-star`](select-star.md) accepts in a CTE or subquery is accepted here too.

## Why is this bad?

Without a schema the columns behind `*` are unknown, so the row type can't
be right.

## Example

```python
from sqlty import SQL

# error: [select-star-no-schema] "SELECT * used but no schema available"
q = SQL[tuple[str]]("--sql\nSELECT * FROM users")
```

Configure a [schema](../../guide/schema-inference.md) or list the
columns with casts. The annotation is not compared with an inferred type, and `check --fix` does not change it.
