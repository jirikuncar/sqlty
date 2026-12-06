---
order: 179
group: "query"
severity: "ignore"
fixable: false
summary: "Call reads only the first row of a query that can return many"
origin: "Python"
---

# first-row-of-many

Default severity: **ignore**

## What it does

Reports a call that reads only the first row of a query when the query can return
more than one: `fetchone()` of a psycopg, sqlite3, aiosqlite or rustmy `execute(...)`,
asyncpg's `fetchrow` and `fetchval`, and the `scalar`, `fetchrow` and `fetchval`
helpers of `sqlty.drivers`.

A query returns at most one row when it aggregates without `GROUP BY`, has
`LIMIT 1` or `FETCH FIRST ROW ONLY`, inserts one row, or when its conditions fix
every column of a primary key, `UNIQUE` constraint, unique index or SQLite `rowid`
of each table it reads, or every `GROUP BY` column, to a constant, a parameter or a
column of a table already fixed. An `OR`, `IN`, range or function call fixes nothing.
A query that reads a table whose keys are unknown, a CTE, a set operation or a
`ROLLUP`, `CUBE` or `GROUPING SETS` is not reported.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
first-row-of-many = "warn"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT NOT NULL UNIQUE, name TEXT NOT NULL, active BOOLEAN NOT NULL);
```

```python
import sqlite3

conn = sqlite3.connect("app.db")
# error: [first-row-of-many] "`fetchone` reads the first row of a query that can return many"
conn.execute("SELECT name FROM users WHERE active").fetchone()
conn.execute("SELECT name FROM users WHERE email = ?", ("a@b.c",)).fetchone()
conn.execute("SELECT count(*) FROM users").fetchone()
```

## Why is this bad?

The rows after the first are dropped without a word. Which row comes first is up
to the database unless the query orders them, so the result can change from one
run to the next.

## How to fix

Fix a key in `WHERE`, or say which row you want with `ORDER BY ... LIMIT 1`.
To accept one call, put `# sqlty: ignore[first-row-of-many]` on its line.

## Configuration

Off by default: reading the first row with `fetchone()` is a workflow the
[psycopg guide](../../guide/psycopg.md) documents. Turn it on to have every
first-row read prove it gets at most one row:

```toml
[tool.sqlty.rules]
first-row-of-many = "warn"
```
