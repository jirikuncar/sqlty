---
order: 175
group: "query"
severity: "warn"
fixable: false
summary: "UPDATE or DELETE without WHERE, or with one always true, which touches every row"
origin: "SQL"
---

# missing-where

Default severity: **warn**

## What it does

Reports an `UPDATE` or `DELETE` with no `WHERE`, or with a `WHERE` true for every row by
its literals alone, on its keyword: inside a CTE too, and with `UPDATE ... FROM` or
`DELETE ... USING`.

```python
from sqlty import SQL

# error: [missing-where] "`DELETE` without `WHERE` removes every row of `users`: add a `WHERE`, or `WHERE true` to mean it"
q = SQL[tuple[()]]("--sql\nDELETE FROM users")
```

A `WHERE` that holds whatever the row, such as `1 = 1` or an `OR` with such a branch, is
reported too, like a `CHECK` that [`constant-check`](constant-check.md) reports:

```python
from sqlty import SQL

# error: [missing-where] "`WHERE id = $1 OR 1 = 1` always holds, so `DELETE` removes every row of `users`: fix the `WHERE`, or write `WHERE true` to mean it"
q = SQL[tuple[()]]("--sql\nDELETE FROM users WHERE id = $1 OR 1 = 1")
```

A bare `WHERE true` says every row is meant:

```python
from sqlty import SQL

# error:
q = SQL[tuple[()]]("--sql\nUPDATE users SET name = 'x' WHERE true")
```

<!-- generated:patterns -->
## What it matches

Of those that fit the same part of the SQL, the first is reported:

- a query `UPDATE <table>`
- a query `DELETE FROM <table>`
- a query `UPDATE <table> WHERE <expr>`
    - `<expr>` is an expression that is true for every row, other than a bare `true`
- a query `DELETE FROM <table> WHERE <expr>`
    - `<expr>` is an expression that is true for every row, other than a bare `true`

<!-- /generated:patterns -->

## Why is this bad?

A forgotten `WHERE`, or one left as `1 = 1` from debugging, rewrites or empties the whole
table, and the database runs it without a complaint.

## How to fix

Write the `WHERE` the statement was meant to have, or `WHERE true` when it is meant to
touch every row.

## Configuration

A warning by default: the statement is valid SQL. Turn it into an error or off:

```toml
[tool.sqlty.rules]
missing-where = "error"
```

Needs no schema. A MySQL `UPDATE` or `DELETE` with `LIMIT` is not reported, and
migrations are not checked.
