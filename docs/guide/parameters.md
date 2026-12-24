---
title: "Type-checked SQL query parameters"
description: How SQLTy types query placeholders like %s, $1, ? and :name from where they sit in the SQL, and checks the arguments each call passes against them.
---

# Query parameters

A placeholder (`%s`, `%(name)s`, `$1`, `?`, `:name`) has no type of its own.
SQLTy gives it one from where it sits in the query, and `sqlty check` compares
the arguments a call passes against it.

`schema.sql`:

```sql
CREATE TABLE users (
    id INTEGER PRIMARY KEY,
    name TEXT NOT NULL,
    age INTEGER,
    born DATE
);
```

```toml
[tool.sqlty]
schema = "schema.sql"
```

## Placeholder styles

| Style | Spelling | Drivers |
|-------|----------|---------|
| format | `%s` | psycopg, MySQL drivers |
| pyformat | `%(name)s` | psycopg, MySQL drivers |
| numeric | `$1`, `$2` | asyncpg, PostgreSQL |
| qmark | `?`, `?1` | sqlite3, MySQL |
| named | `:name` | sqlite3, SQLAlchemy's `text()` (`dialect = "sqlite"`, `"postgres"` or `"mysql"`) |

`%%` is a literal `%`. A placeholder inside a string literal or a comment is
text. `:name` is read as SQLAlchemy reads it: `::int` casts, array slices such as
`a[1:2]`, and `:a::int` are not placeholders. In PostgreSQL `?` is also the JSONB operator, so it is a placeholder
only when the query does not parse otherwise.

## Where a parameter gets its type

| Context | Example | Parameter |
|---------|---------|-----------|
| Comparison | `age > %s` | the column's type (`int`) |
| `BETWEEN`, `IN (...)`, `IN (SELECT ...)` | `id IN (%s, %s)` | the other side's type |
| `LIKE` | `name LIKE %s` | `str` |
| `INSERT` and `UPDATE` | `INSERT INTO users (name) VALUES (%s)` | the target column's type |
| Cast | `%s::date`, `CAST(%s AS int)` | the cast type |
| `LIMIT`, `OFFSET`, `FETCH` | `LIMIT %s` | `int` |
| `= ANY(...)` | `id = ANY(%s)` | `list[int]` |
| Known function | `lower(%s)`, `coalesce(age, %s)`, `lpad(name, %s, %s)`, `pg_notify(%s, %s)` | the signature's types |
| Schema function | `finish_job(%s, %s)` with `CREATE FUNCTION finish_job(job_id bigint, ...)` | the declared argument types, when the overloads a call fits agree |

A `NOT NULL` target column also makes the parameter non-null, and a nullable
one nullable. Where the context says nothing (a bare `SELECT %s`, an unknown
table) the parameter stays untyped. A named parameter, or `$1`, used more than once
takes the type of its first typed use; in PostgreSQL a later comparison with another type,
such as `id = %(x)s OR name = %(x)s`, is reported as
[`rejected-query`](../reference/rules/rejected-query.md). psycopg sends a `UUID`, a date or
time and a number with a type of their own, so where a call passes one,
`%(x)s::text = name OR id = %(x)s` and `day > %(d)s - 7` are read with that type.

`sqlty.core.analyze_params` returns them:

```pycon
>>> from sqlty.core import analyze_params
>>> schema = "CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL, age INTEGER)"
>>> [(p.number, p.python_type, p.nullable) for p in analyze_params("INSERT INTO users VALUES (%s, %s, %s)", schema_sql=schema)]
[(1, 'int', False), (2, 'str', False), (3, 'int', True)]
```

## Checking calls

A call of a [marked helper](helpers.md) is checked when it spells out its
arguments. The helper takes them as a parameter named `params`, `parameters`
or `args` holding a tuple, list or dict literal, as `*args`, or as
`**params`:

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...] = (), /) -> None: ...

execute("SELECT id FROM users WHERE id = %s AND age > %s", (1, 18))

# error: [param-type-mismatch] "parameter 2 expects int, got bytes"
execute("SELECT id FROM users WHERE id = %s AND age > %s", (1, b"1"))

# error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
execute("SELECT id FROM users WHERE id = %s AND age > %s", (1,))
```

[`param-type-mismatch`](../reference/rules/param-type-mismatch.md) judges an
argument only where its type is stated: a literal, a variable annotated or
assigned a class, a call of a known class. An argument of unknown type is
never reported. Text (`str`) is accepted everywhere because the server coerces
it, `int`, `float` and `Decimal` are interchangeable, and an explicit cast
(`%s::text`) takes anything. `None` is reported only for a parameter stored in
a `NOT NULL` column. SQLite is dynamically typed, so with `dialect = "sqlite"`
only `None` and the parameter count are checked.

```python
from datetime import date
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: tuple[object, ...] = (), /) -> None: ...

def register(name: str, born: date, age: int | None, other) -> None:
    execute("INSERT INTO users (id, name, born) VALUES (%s, %s, %s)", (1, name, born))
    execute("INSERT INTO users (id, name) VALUES (%s, %s)", (1, other))
    # error: [param-type-mismatch] "parameter 3 expects datetime.date, got int"
    execute("INSERT INTO users (id, name, born) VALUES (%s, %s, %s)", (1, name, 5))
```

Named placeholders match a dict literal or keyword arguments.
[`param-count-mismatch`](../reference/rules/param-count-mismatch.md) reports
names the call does not pass, an error. [`extra-param`](../reference/rules/extra-param.md)
reports keys the query does not use, a warning since the drivers ignore them;
`extra-param = "error"` in `[tool.sqlty.rules]` fails the check on them:

```python
from typing import Annotated, LiteralString
from sqlty import SQL

def execute(query: Annotated[LiteralString, SQL], params: dict[str, object], /) -> None: ...
def run(query: Annotated[LiteralString, SQL], /, **params: object) -> None: ...

execute("DELETE FROM users WHERE id = %(id)s", {"id": 1})
# error: [extra-param] "call passes extra parameter 'ident'"
# error: [param-count-mismatch] "call is missing parameter 'id'"
execute("DELETE FROM users WHERE id = %(id)s", {"ident": 1})
# error: [param-type-mismatch] "parameter 'age' expects int, got bytes"
run("DELETE FROM users WHERE age = %(age)s", age=b"1")
```

## Driver calls

`cursor.execute(query, params)`, `executemany` (each row), and
`connection.execute(...)` are checked on psycopg, sqlite3 and aiosqlite
receivers, `cursor.execute` and `executemany` on rustmy ones,
`execute_fetchall` and `execute_insert` on aiosqlite ones, and
`execute`, `fetch`, `fetchrow`, `fetchval`, `executemany` and `fetchmany` (each
row) on asyncpg ones. The receiver must be evident in the file: bound to
`psycopg.connect(...)`, `sqlite3.connect(...)`, `aiosqlite.connect(...)`,
`asyncpg.connect(...)`, `rustmy.connect(...)`, `rustmy.aio.connect(...)`,
`rustmy.Pool(...)`, `rustmy.aio.create_pool(...)`, `<connection>.cursor()` or
`<pool>.acquire()` (also as `with ... as name` and
awaited), or annotated with a driver class, directly or through an alias, a `type`
statement or a `NewType` the file binds once, or an alias or `NewType` it imports from
another checked module, with or without a row type (`Connection[Row]`). The `execute` and `scalar` helpers of `sqlty.drivers.psycopg` are checked the same way, with no receiver to see.
The query is read as a helper's is: a literal, `SQL[T]("...")` of one, a name bound to
one, a `psycopg.sql` composition, a concatenation, or a [query built in
branches](query-variants.md). With a schema, the query is also checked against it like a
marked one, with no `--sql` marker: unknown tables and columns, `insert-missing-column` and
the other SQL rules, and `sqlty breaking` compares it across revisions. A query it cannot
read is [`dynamic-query`](../reference/rules/dynamic-query.md) or
[`unchecked-query`](../reference/rules/unchecked-query.md), unless it is the query
parameter of the helper the call is in. `rewrite` leaves it as written.
A Django cursor of `connection` or `connections[...]` is checked like a psycopg one, and so is
`Model.objects.raw(query, params)`.
SQLAlchemy's `execute(text(query))`, and `scalar`, `scalars`, `stream` and `stream_scalars`
with `text()`, on a receiver named by a variable are checked too; their
parameters when they are a dict literal and the dialect reads `:name` (`postgres`, `sqlite`,
`mysql`).
A call with no parameters is a `param-count-mismatch` when the query has
placeholders, and a single value passed as the parameters,
`execute(query, user_id)`, is a `param-type-mismatch`: the driver wants a
sequence, `(user_id,)`. rustmy is the exception: it binds a single value to the
query's one placeholder.

```python
import sqlite3

conn = sqlite3.connect("app.db")
# error: [param-count-mismatch] "query has 1 parameter, the call passes 0"
conn.execute("SELECT id FROM users WHERE id = ?")
```

A connection passed to a function counts when its parameter is annotated:

```python
import aiosqlite

async def rename(db: aiosqlite.Connection, name: str) -> None:
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    await db.execute("UPDATE users SET name = ? WHERE id = ?", (name,))
```

asyncpg-style `*args` numbers its placeholders `$1`, `$2`, ...:

```python
from typing import Annotated, LiteralString
from sqlty import SQL

async def fetch(query: Annotated[LiteralString, SQL], *args: object) -> list[object]: ...

async def main() -> None:
    await fetch("SELECT id FROM users WHERE id = $1 AND name = $2", 1, "a")
    # error: [param-count-mismatch] "query has 2 parameters, the call passes 1"
    await fetch("SELECT id FROM users WHERE id = $1 AND name = $2", 1)
```

## Typed parameters

`SQL[R, P]` types the parameters of a query as `P`, next to its rows `R`. Your
type checker then checks the values you pass, without running `sqlty check`.
`sqlty rewrite` writes `P`; turn it off with
[`param-types = false`](../reference/configuration.md#param-types).

```toml
[tool.sqlty]
schema = "schema.sql"
```

```python
by_id = "--sql\nSELECT name FROM users WHERE id = %(id)s"
by_name = "--sql\nSELECT id, born FROM users WHERE name = %s AND age > %s"
count = "--sql\nSELECT count(*) FROM users"
# rewritten-file: import datetime
# rewritten-file: import typing
# rewritten-file: from sqlty import SQL
# rewritten-file:
# rewritten-file:
# rewritten-file: # sqlty: generated
# rewritten-file: class ByIdParams(typing.TypedDict):
# rewritten-file:     id: int | None
# rewritten-file:
# rewritten-file:
# rewritten-file: by_id = SQL[tuple[str], ByIdParams]("--sql\nSELECT name FROM users WHERE id = %(id)s")
# rewritten-file: by_name = SQL[tuple[int, datetime.date | None], tuple[str | None, int | None]]("--sql\nSELECT id, born FROM users WHERE name = %s AND age > %s")
# rewritten-file: count = SQL[tuple[int]]("--sql\nSELECT count(*) FROM users")
```

- Positional parameters are a `tuple`, one item per placeholder.
- Named parameters are a `TypedDict`, one key per name, generated after the
  imports below a `# sqlty: generated` line. `sqlty strip` removes it. When
  `requires-python` rules out Python 3.14, it is `closed=True`
  ([PEP 728](https://peps.python.org/pep-0728/)), so an extra key is a type error.
- A query without parameters keeps `SQL[R]`. Write `NoParams` yourself to
  accept only `()`, `{}` or nothing.
- A parameter is `T | None` unless a `NOT NULL` column stores it, and
  `typing.Any` when its type is unknown. A cast parameter (`%s::int`) is the cast type,
  though `check` accepts any argument for it, which the server converts.
- A parameter stored in, or compared by `=` or `IN` with, a column of known
  values (an enum or a `CHECK` list) is a `typing.Literal` of those values.

`rewrite` writes `P` for every `SQL[R]` call that has none, and keeps a `P`
you wrote. `sqlty check` compares a `P` you wrote with the query
([`params-type-mismatch`](../reference/rules/params-type-mismatch.md)), and
`R` as for any query. Its fixes rewrite `R` and keep `P`.

```python
from sqlty import SQL

# error: [stale-type] "SQL[tuple[str | None]] should be SQL[tuple[str]]"
by_id = SQL[tuple[str | None], tuple[int]]("--sql\nSELECT name FROM users WHERE id = %s")
# error: [params-type-mismatch] "tuple[int, int] has 2 items but the query has 1 parameter"
by_name = SQL[tuple[int], tuple[int, int]]("--sql\nSELECT id FROM users WHERE name = %s")
```

`P` defaults to `Any`, so `SQL[R]` takes any parameters and every `SQL[R]` you
already have stays valid. A query is typed like a function from `P` to `R`: a
query that takes `int | None` fits where one that takes `int` is expected, and
one whose rows are `tuple[str]` fits where `tuple[str | None]` rows are
expected, not the other way around:

```python
from sqlty import SQL


def names(query: SQL[tuple[str | None], tuple[int]]) -> None: ...


names(SQL[tuple[str], tuple[int | None]]("--sql\nSELECT name FROM users WHERE age = %s"))
# error:
```

!!! warning "Type checkers become stricter than the driver"
    `P` says what the query needs, not everything psycopg accepts. A type
    checker rejects a list for a `tuple`, text for another type (the server
    would convert it), and a `dict[str, Any]` or extra keys for a `TypedDict`.
    Set `param-types = false` to keep `SQL[R]`.

### `bind`

`query.bind(params)` checks `params` against `P` and returns a `Bound[R]`, a
`(query, params)` tuple. `cursor.execute(*bound)` runs it, and the
[psycopg helpers](psycopg.md) take it in place of the query. You only need it
where your type checker does not check `P` otherwise:

```python
from typing import TypedDict

from sqlty import SQL, NoParams


class ById(TypedDict):
    id: int


by_id = SQL[tuple[str], ById]("--sql\nSELECT name FROM users WHERE id = %(id)s")
by_name = SQL[tuple[int], tuple[str]]("--sql\nSELECT id FROM users WHERE name = %s")
count = SQL[tuple[int], NoParams]("--sql\nSELECT count(*) FROM users")

by_id.bind({"id": 1})
by_name.bind(("alice",))
count.bind(())
# error:
```

### What each type checker checks

| Call | mypy | pyright | ty |
|------|------|---------|----|
| `query.bind(params)` | yes | yes | yes |
| `execute(conn, query, params)` | no | yes | yes |
| `scalar(conn, query, params)` | no | no | no |

!!! note "Use `bind` to check `params` on mypy"
    mypy cannot infer `P` from a dict literal for a `TypedDict`
    ([python/mypy#19201](https://github.com/python/mypy/issues/19201)), so
    `execute` keeps a signature that takes any parameters on mypy. `scalar`
    keeps it on every checker. `execute(conn, query.bind(params))` and
    `scalar(conn, query.bind(params))` check `params` everywhere.
