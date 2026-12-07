---
order: 481
group: "query"
severity: "ignore"
fixable: false
summary: "LIKE pattern starting with a wildcard on a column only a B-tree index covers"
origin: "SQL"
---

# leading-wildcard-like

Default severity: **ignore**

## What it does

Reports `LIKE` or `ILIKE` with a pattern that starts with `%` or `_`, on a PostgreSQL column
that a B-tree index leads, when no other kind of index covers the column.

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

Off by default: the rule trusts the schema files to list every index, and a scan of a small
table costs nothing. Turn it on where they do:

```toml
[tool.sqlty.rules]
leading-wildcard-like = "warn"
```

PostgreSQL only. A pattern held in a parameter, a column without an index and a column
any GIN, GiST or expression index covers are not reported.
