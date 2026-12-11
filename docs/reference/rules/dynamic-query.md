---
order: 390
group: "rewrite"
severity: "ignore"
fixable: false
summary: "Helper or driver query that is not a string literal"
origin: "Python"
---

# dynamic-query

Default severity: **ignore**

## What it does

Reports a call to a helper (a function with an `Annotated[..., SQL]` query parameter)
or a [driver call](../../guide/parameters.md#driver-calls) whose query is not a string
literal: a variable, a constant, an f-string, a call that returns the query, or a
concatenation. A psycopg composition is `unchecked-query` instead, and a helper's own
query parameter forwarded to another helper or a driver call is not reported: the calls of
the outer helper are checked. A query built from literals is checked instead, along
every path that builds it ([query variants](../../guide/query-variants.md)); a query
with more variants than `max-query-variants` is reported here, with their count.

Off by default: passing a helper a query held in a variable or built by a call is
common and not wrong, and sqlty cannot read every such query, so the rule would report
working code. Turn it on to list the helper calls `check` skips; with
`preview = false` that includes the queries built in branches:

```toml
[tool.sqlty]
schema = "schema.sql"
preview = false

[tool.sqlty.rules]
dynamic-query = "warn"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);
```

```python
from typing import Annotated, LiteralString

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...


def fetch_one[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> T:
    return fetch_all(query, form)[0]


def build() -> LiteralString: ...


NAMES = "SELECT name FROM users"
# error: [dynamic-query] "query is not a string literal, so it is not checked"
names = fetch_all(NAMES, str)
# error: [dynamic-query] "query is not a string literal, so it is not checked"
rows = fetch_all(build(), int)
ids = fetch_one("SELECT id FROM users", int)
```

A marked literal joined with `+` is part of a query, not a query, so the call is
`dynamic-query` too:

```python
from typing import Annotated, LiteralString

from sqlty import SQL


def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...


def where() -> LiteralString: ...


# error: [dynamic-query] "query is not a string literal, so it is not checked"
rows = fetch_all("--sql\nSELECT id FROM users WHERE " + where(), int)
```

In Go, `sqlty-vet` reports a query that is not a constant string where it is converted
to `sqlty.SQL`, or passed to a `database/sql`, pgx, sqlx or scany call; `string(q)` of a
`sqlty.SQL` value is checked as `q`:

```go
sqlty.SQL[sqlty.NoRows, sqlty.NoParams](q)             // dynamic-query
db.Query(fmt.Sprintf("SELECT %s FROM users", column))  // dynamic-query
db.Query("SELECT id FROM users WHERE " + where)        // dynamic-query
db.Query(string(users.GetUser), id)                    // checked, not reported
```

## Why is this bad?

sqlty reads queries from the source text, so it never sees these: the row type is not
compared with the query and the parameters are not checked. Nothing reports them by
default, so you cannot tell which calls sqlty skipped. `sqlty check --statistics`
counts them under `dynamic-query`.

## Fix

Pass the query as a string literal at the call. To audit a codebase, set the rule to
`warn` and look at what it lists.
