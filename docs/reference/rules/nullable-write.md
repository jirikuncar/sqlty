---
order: 268
group: "names"
severity: "warn"
fixable: false
summary: "INSERT, UPDATE or MERGE writes a value that can be NULL to a NOT NULL column"
origin: "SQL"
---

# nullable-write

Default severity: **warn**

## What it does

Reports a value that can be NULL, such as a nullable column, a scalar subquery or a
`LEFT JOIN` column, that a write puts in a column the schema declares `NOT NULL`. It
checks the same statements as [`null-write`](null-write.md), which reports a literal
`NULL`. A condition that rules NULL out is taken into account: a `WHERE`, the `AND` of
a `MERGE` clause and the earlier clauses of its kind, and
`ON CONFLICT DO UPDATE SET col = EXCLUDED.col` follows the value the INSERT proposed.
A NULL that only a parameter can bring, also through a VALUES list, `unnest`, CTE or
derived table it fills, is not reported. Of an argument written directly, as in
`SET col = %s`, `sqlty check` compares the Python type with the column (see
[`params-type-mismatch`](params-type-mismatch.md)); one that takes another way is not
checked. A nullable column or a `LEFT JOIN` next to the parameter is still reported.

<!-- generated:patterns -->
## What it matches

- a write `<column> = <value>`
    - `<column>` is a column the schema declares `NOT NULL`
    - `<value>` is an expression that can be null, other than `NULL`

<!-- /generated:patterns -->

## Why is this bad?

PostgreSQL rejects the statement with `NotNullViolation` when the value is NULL, which
the code may not have met yet: a subquery that finds no row, a row without a nickname.

## Example

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE person (id INT PRIMARY KEY, first_name TEXT NOT NULL, nickname TEXT);
CREATE TABLE pet (id INT PRIMARY KEY, name TEXT NOT NULL);
```

```python
# error: [nullable-write] "`person.first_name` is NOT NULL, but `nickname` can be NULL"
nick = "--sql\nUPDATE person SET first_name = nickname WHERE id = %s"
# error: [nullable-write] "`person.first_name` is NOT NULL, but `(SELECT name FROM pet LIMIT 1)` can be NULL"
pet = "--sql\nUPDATE person SET first_name = (SELECT name FROM pet LIMIT 1) WHERE id = %s"
# error:
known = "--sql\nUPDATE person SET first_name = nickname WHERE nickname IS NOT NULL"
```

Use `COALESCE` with a fallback, or a `WHERE` that keeps the NULL out.
