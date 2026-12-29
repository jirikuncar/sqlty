---
order: 176
group: "query"
severity: "ignore"
fixable: false
summary: "LIKE pattern starting with a wildcard on a column only B-tree or hash indexes lead"
origin: "SQL"
---

# leading-wildcard-like

Default severity: **ignore**

## What it does

Reports `LIKE` or `ILIKE` with a pattern that starts with `%` or `_`, on a PostgreSQL column
that a B-tree or hash index leads, when no GIN, GiST or other index reads the column. Only a
`WHERE` conjunct of a query on one table is judged, and only when no other conjunct names an
indexed column, which PostgreSQL could probe instead.

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
leading-wildcard-like = "warn"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
CREATE INDEX users_name ON users (name);
```

```python
from sqlty import SQL

# error: [leading-wildcard-like] "a pattern starting with `%` cannot use the B-tree index on `users.name`, so PostgreSQL reads every row: a `pg_trgm` GIN index (`gin_trgm_ops`) serves it"
q = SQL[tuple[int]]("--sql\nSELECT id FROM users WHERE name LIKE '%son'")
```

<!-- generated:patterns -->
## What it matches

- a condition `<column> LIKE <pattern>` or `<column> ILIKE <pattern>`
    - `<column>` is a column that a B-tree or hash index starts with, that no other index holds, in a query of one table with no other indexed condition
    - `<pattern>` is a pattern that starts with `%` or `_`

<!-- /generated:patterns -->

## Why is this bad?

A B-tree finds values by their leading characters. A pattern that starts with a wildcard has
none, so PostgreSQL reads the whole table and tests every row, even with
`enable_seqscan = off`. The index on the column suggests the query was meant to use it.

## How to fix

Add a trigram index, which serves patterns with leading wildcards:

```sql
CREATE EXTENSION IF NOT EXISTS pg_trgm;
CREATE INDEX users_name_trgm ON users USING gin (name gin_trgm_ops);
```

Or match from the start of the value (`LIKE 'son%'`), which the B-tree serves with the `C`
collation or a `text_pattern_ops` index.

## Configuration

Off by default for now: it reads only the indexes the schema files create, so an index
made elsewhere goes unseen and the rule would report a query the database serves well.
Turn it on where the schema files hold every index:

```toml
[tool.sqlty.rules]
leading-wildcard-like = "warn"
```

PostgreSQL only. A pattern held in a parameter or with an `ESCAPE` clause, a column no
B-tree or hash index leads, and a column a GIN, GiST or other index reads, alone or in an
expression, are not reported.
