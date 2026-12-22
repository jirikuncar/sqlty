---
order: 240
group: "names"
severity: "warn"
fixable: false
summary: "Construct that parses but is not typed"
origin: "SQL"
---

# unsupported-syntax

Default severity: **warn**

## What it does

Reports a query that parses, but uses a construct SQLTy does not type: an expression it has no rule for, `VALUES` outside PostgreSQL, MySQL and SQLite (unless it is the source of an `INSERT` without `RETURNING`, where nothing reads its types), `*` over a `USING` or `NATURAL` join, a column of a table function or of a `FROM`/`USING` source of a DML statement, branches of a set operation that disagree on a type, a `sqlc.slice(name)` of a query file that is not the list of an `IN (...)`. The result is not trusted, so the column stays untyped.

With [`version`](../configuration.md#version) set, it also reports syntax the oldest allowed
server version lacks, naming the version that adds it; those columns stay typed.

```toml
[tool.sqlty]
version = ">=16"
```

```python
from sqlty import SQL

# error: [unsupported-syntax] "`JSON_TABLE` needs PostgreSQL 17; this database allows >=16"
q = SQL[tuple[int | None]]("--sql\nSELECT jt.x FROM JSON_TABLE('[]'::jsonb, '$[*]' COLUMNS (x INT PATH '$.x')) AS jt")
```

```toml
[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
unsupported-syntax = "warn"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER, name TEXT);
```

```python
from sqlty import SQL

# error: [unsupported-syntax] "expression `1 OPERATOR(pg_catalog.+) 1` is not typed"
q = SQL[tuple[object]]("--sql\nSELECT 1 OPERATOR(pg_catalog.+) 1")
```

### `INSERT ... VALUES` in another dialect

```toml
[tool.sqlty]
dialect = "duckdb"
schema = "schema.sql"

[tool.sqlty.rules]
stale-rewrite = "ignore"
```

```python
# error:
a = "--sql\nINSERT INTO users (id, name) VALUES (1, 'a')"
# error: [unsupported-syntax] "a VALUES list is not typed"
b = "--sql\nINSERT INTO users (id, name) VALUES (1, 'a') RETURNING id"
# error: [unsupported-syntax] "a VALUES list is not typed"
c = "--sql\nSELECT * FROM (VALUES (1, 'a')) AS v"
```

## Why is this bad?

SQLTy does not guess a type for a construct it does not understand. Without this rule the column is untyped and nothing says why; with it, every untyped column has a diagnostic. Placeholders such as `$1` are untyped by nature and not reported, and so is `NULL`, whose SQL type is unknown (as a result column, its row type is `None`).

## How to fix

Cast the expression to a type: `(1 OPERATOR(pg_catalog.+) 1)::INTEGER`. For a `*` over a `USING` join, list the columns. To accept one case, put `# sqlty: ignore[unsupported-syntax]` on its line.

## Configuration

A warning by default: the SQL is valid, but SQLTy cannot type the construct, so the query is
not fully checked. A warning tells you why without failing CI on SQLTy's gaps. Make it
fail, or turn it off:

```toml
[tool.sqlty.rules]
unsupported-syntax = "error"
```

Does not need a schema, but without one only constructs are reported, not unresolved names.
