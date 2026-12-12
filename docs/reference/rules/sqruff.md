---
order: 160
group: "query"
severity: "ignore"
fixable: false
summary: "Finding of sqruff's lint rules in a query"
origin: "Python"
---

# sqruff

Default severity: **ignore**

## What it does

Reports what the lint rules of [sqruff](https://github.com/quarylabs/sqruff)
find in a query, in the project's dialect: its core rules, or those the project's
sqruff configuration selects. The message starts with the sqruff
rule code, such as `AM06`, and ends with the sqruff dialect and the configuration files
in effect; the underline is the part of the query it is about.

```toml
[tool.sqlty.rules]
sqruff = "warn"
```

```python
from sqlty import SQL

# error: [sqruff] "AM06: Inconsistent column references in 'GROUP BY/ORDER BY' clauses. (postgres)"
query = SQL[tuple[str, int]]("""--sql
SELECT name, COUNT(*) AS n
FROM users
GROUP BY 1
ORDER BY name""")
```

Every query SQLTy checks is linted, whatever its string looks like: escape
sequences are read, and the underline lands on the source they are written in.
Placeholders (`%s`, `%(name)s`, `?`) are read as names, and a finding on one is
dropped. A query of over 4,096 words and symbols is not linted: sqruff takes
seconds on one that long.

## Why is this bad?

sqruff's core rules catch queries that run but read badly or mean something
other than they seem: a `DISTINCT` that looks like a function, an alias never
used, an `ORDER BY` that mixes positions and names.

## How to fix

Follow the rule: the [sqruff rules](https://playground.quary.dev/docs/reference/rules/) page
explains each code.

## Configuration

Off by default, as these rules judge style rather than types. Turn it on per
project:

```toml
[tool.sqlty.rules]
sqruff = "warn"
```

sqruff's layout rules are left out: [`sqlty format`](../../guide/formatting.md)
lays out queries. Only the Python checks (`sqlty check`, `sqlty server` and the
playground) run this rule: the ESLint plugin and `sqlty-vet` ignore it. In the editor, a
query is linted again only when its text changes, so an edit costs one query's lint.

SQLTy reads the sqruff configuration (`.sqlfluff`, `.sqruff`, `.sqruff.ini`,
`pyproject.toml` or `sqruff.toml`) in the directory of `sqlty.toml` or `pyproject.toml`,
and none outside it, so CI and your machine agree. Its `rules`, `exclude_rules` and rule
options apply; the dialect stays the project's, and layout rules stay with `sqlty format`.
The playground has no project directory and runs the core rules.
See [Configuration](../../guide/formatting.md#configuration). `# sqlty: ignore[sqruff]` on the line a query's string
starts silences all its findings.
