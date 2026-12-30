---
order: 150
group: "query"
severity: "warn"
fixable: false
summary: "Query that does not parse, so SQLTy cannot check it"
origin: "Python"
---

# unparsed-query

Default severity: **warn**

## What it does

Reports a query that does not parse in the configured dialect: a `--sql`
string, the argument of `SQL[T](...)`, or a string passed to an
`Annotated[LiteralString, SQL]` parameter. The message quotes sqlparser's
error, which points at the token it could not read. A query whose expressions
nest more than 1000 levels deep, such as a chain of a thousand `OR`s, or that
chains more than 1000 `UNION`, `INTERSECT` or `EXCEPT` operations, is not
analyzed either: its depth bounds the time and memory the analysis takes.

In a string of several statements, each one is read on its own. A schema or
maintenance statement that does not parse, such as `ALTER SEQUENCE` or
`VACUUM`, is not reported: no rule of `sqlty check` reads it. One that defines a
query, such as `CREATE VIEW`, is.

```toml
[tool.sqlty.rules]
unparsed-query = "warn"
```

```python
from sqlty import SQL

# error: [unparsed-query] "found: DOCUMENT"
q = SQL[tuple[str]]("--sql\nSELECT NULL::xml IS DOCUMENT")

# Not reported: no rule reads the statement.
r = "--sql\nALTER SEQUENCE order_ids OWNED BY orders.id"
```

## Why is this bad?

A query SQLTy cannot parse gets no row type, so its annotation is not checked
against the columns and a rewrite skips it. Once a query is unparsed, the
coverage gap is silent unless this rule is on. `sqlty check --statistics`
counts such queries as `unparsed` either way.

## How to fix

Rewrite the query in a form the parser reads, or leave it: a query sqlparser
does not support in your dialect stays unchecked. To accept one case, put
`# sqlty: ignore[unparsed-query]` on its line.

## Configuration

A warning by default: SQLTy's parser may not read SQL your database accepts, so the
warning lists the queries SQLTy cannot check without failing CI. Make it fail, or turn
it off:

```toml
[tool.sqlty.rules]
unparsed-query = "ignore"
```
