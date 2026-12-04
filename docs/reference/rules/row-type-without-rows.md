---
order: 356
group: "rewrite"
severity: "error"
fixable: true
summary: "SQL[R] on a statement that returns no rows"
origin: "Python"
---

# row-type-without-rows

Default severity: **error**

## What it does

Flags a row type on a statement the database runs without a result set: an `INSERT`,
`UPDATE`, `DELETE` or `MERGE` without `RETURNING`, or a schema change such as
`CREATE TABLE`, `ALTER TABLE`, `DROP` or `TRUNCATE`. `SQL[None]` and `SQL[tuple[()]]`,
which spell out that no column comes back, are accepted.

`schema.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, name TEXT NOT NULL);
```

```toml
[tool.sqlty]
schema = "schema.sql"
param-types = false
```

```python
from sqlty import SQL

# error: [row-type-without-rows] "SQL[tuple[int]] should be SQL: the statement returns no rows"
add = SQL[tuple[int]]("--sql\nINSERT INTO users (name) VALUES (%s)")
# error: [row-type-without-rows] "SQL[tuple[int] | None] should be SQL: the statement returns no rows"
copy = SQL[tuple[int] | None]("--sql\nWITH n AS (SELECT 'a' AS name) INSERT INTO users (name) SELECT name FROM n")
added = SQL[tuple[int]]("--sql\nINSERT INTO users (name) VALUES (%s) RETURNING id")
```

## Why is this bad?

`R` promises rows that never come. psycopg's `fetchone()` raises `ProgrammingError: the
last operation didn't produce records`, and `cursor.description` is `None`.

## Fix

`sqlty check --fix .` drops the row type, or writes `None` where a parameter type follows
it:

```python
from sqlty import SQL

add = SQL[tuple[int]]("--sql\nINSERT INTO users (name) VALUES (%s)")
named = SQL[tuple[int], tuple[str]]("--sql\nINSERT INTO users (name) VALUES (%s)")
# fixed: from sqlty import SQL
# fixed:
# fixed: add = SQL("--sql\nINSERT INTO users (name) VALUES (%s)")
# fixed: named = SQL[None, tuple[str]]("--sql\nINSERT INTO users (name) VALUES (%s)")
```

Add `RETURNING` instead to read what the statement wrote.
