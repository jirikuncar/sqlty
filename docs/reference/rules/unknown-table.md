---
order: 180
group: "names"
severity: "error"
fixable: true
summary: "Table the schema does not define"
origin: "SQL"
---

# unknown-table

Default severity: **error**

## What it does

Reports a query that reads a table the configured schema does not define: a `FROM` or `JOIN` item, a DML target with `RETURNING`, a qualifier (`x.id`, `x.*`) that names no table or alias in the query, or, in MariaDB, a
sequence no `CREATE SEQUENCE` defines.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
unknown-table = "warn"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from sqlty import SQL

# error: [unknown-table] "table `user` is not defined in the schema"
q = SQL[tuple[int]]("--sql\nSELECT id FROM user")
```

When one table, view or CTE of the schema is close to the name, the message says which,
and `sqlty check --fix` (or the editor's quick fix) writes it in place of the name of a
`FROM` or `JOIN` item, keeping its schema qualifier and quotes:

```python
from sqlty import SQL

# error: [unknown-table] "table `userz` is not defined in the schema; did you mean `users`?"
q = SQL[tuple[int]]("--sql\nSELECT id FROM userz")
```

## Why is this bad?

A column of an unknown table has no type, so the annotation of the row is not checked. A typo in a table name, or a table missing from the schema dump, hides every column below it.

## How to fix

Fix the name, or add the table to the schema file. CTEs, derived tables, views in the schema, table functions (`generate_series`, `unnest`), PostgreSQL system catalogs (`pg_catalog`, `information_schema`, `pg_*`) and DML `FROM`/`USING` sources are not reported. To accept one case, put `# sqlty: ignore[unknown-table]` on its line.

## Configuration

An error by default: the database rejects such SQL. Lower or turn it off:

```toml
[tool.sqlty.rules]
unknown-table = "warn"
```

Only checked when a schema with tables is configured: without one every table is unknown, so the rule stays silent. Applies to the `postgres`, `mysql` and `sqlite` dialects. Case is folded as the database does, so `Users` and `users` are one table.
