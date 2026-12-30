---
order: 267
group: "names"
severity: "error"
fixable: false
summary: "INSERT, UPDATE or MERGE writes NULL to a NOT NULL column"
origin: "SQL"
---

# null-write

Default severity: **error**

## What it does

Reports a `NULL` that an `INSERT ... VALUES`, an `INSERT ... SELECT`, an
`UPDATE ... SET`, an `ON CONFLICT DO UPDATE SET` or a `MERGE` action writes to a
column the schema declares `NOT NULL`. PostgreSQL only: SQLite and MySQL give some
NOT NULL columns a value for `NULL` (a `rowid`, an `AUTO_INCREMENT`). A table with a
`BEFORE` row trigger for the statement is not checked, since the trigger may replace
the value.

<!-- generated:patterns -->
## What it matches

- a write `<column> = <value>`
    - `<column>` is a column the schema declares `NOT NULL`
    - `<value>` is `NULL`, cast or not

<!-- /generated:patterns -->

## Why is this bad?

PostgreSQL rejects the statement with `NotNullViolation` at runtime.

## Example

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE person (id INT PRIMARY KEY, first_name TEXT NOT NULL, nickname TEXT);
```

```python
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
clear = "--sql\nUPDATE person SET first_name = NULL WHERE id = %s"
# error: [null-write] "`person.first_name` is NOT NULL, but NULL is written to it"
add = "--sql\nINSERT INTO person (id, first_name) VALUES (%s, NULL)"
```

Write a value, or drop `NOT NULL` from the column. A value that only may be NULL is
[`nullable-write`](nullable-write.md).
