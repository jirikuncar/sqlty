<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-dark.svg">
    <img src="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-light.svg" alt="SQLTy" width="300">
  </picture>
</h1>

[![PyPI](https://img.shields.io/pypi/v/sqlty.svg)](https://pypi.org/project/sqlty/)
[![Python 3.14+](https://img.shields.io/badge/python-3.14+-blue.svg)](https://www.python.org/downloads/)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

Your SQL already knows its types. SQLTy tells Python.

Type-checked raw SQL for Python, like Rust's SQLx but with no database. sqlty
reads your schema dump or migrations, infers the row and parameter types of the
queries in your Python strings, and lints them for the mistakes the database
accepts. It never imports or runs your code.

**Documentation: [sqlty.kuncar.dev](https://sqlty.kuncar.dev/)** ·
**Try it in your browser: [Playground](https://sqlty.kuncar.dev/playground/)**

## Try it on your code

```bash
uvx sqlty check --schema schema.sql src/
```

`check` only reads: like ruff or mypy, it reports each problem as
`file:line: [rule] message` and exits non-zero, in CI, pre-commit or the
[VS Code extension](https://marketplace.visualstudio.com/items?itemName=jirikuncar.sqlty).
Writing row types into your code with `sqlty rewrite` is optional.

Rows are typed end to end with psycopg 3; with other drivers sqlty checks the query
and its parameters, and you annotate what the cursor returns
([Drivers](https://sqlty.kuncar.dev/guide/drivers-and-orms/)).

## How it works

Drivers return rows of `Any`, so nothing ties a query's columns to the code
that reads them. Start a query with `--sql` and a newline. `sqlty check` then
checks it against your `CREATE TABLE` statements, and `sqlty rewrite .` can add
the row type it infers:

```toml
# pyproject.toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL, email VARCHAR(255) NOT NULL);
```

```python
query = "--sql\nSELECT id, name, email FROM users"
# rewritten: query = SQL[tuple[int, str, str]]("--sql\nSELECT id, name, email FROM users")
```

[Open in playground](https://sqlty.kuncar.dev/playground/#eJw9jcsKwjAURH_lkpWFdiN0o7iI5arFPiRGsZBNSWMN9GGbdiHiv9tQdDGbM8OcNzHt2EtFVkC6UfUv2IAgnme6SojmjBEGHHThQpPXygVV57qCHUtjGI3qjSCiIS4QIx9TZU8ChpQjcLqNcN7AQhcQJhz3yODEwpiyDI6YzZ_A8cYhSadcouhnuFIWHChbLH3f-ZfO2qoKnVdKDtb1bM1Q9spYLNvmrktLyecL_GI_Gw)

`SQL[T]` is a `str` subclass, so the query still runs anywhere a string does,
and mypy, pyright and ty see `T`. Without a schema, casts such as `id::INTEGER`
type the columns; a query with neither stays as it is. With a space instead of
the newline, `"--sql SELECT ..."` is a SQL comment, and `sqlty check` warns.

## What it catches

### A migration changes a column

```toml
[tool.sqlty]
schema = "schema.sql"
```

A migration dropped `NOT NULL` from `email`.

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT);
```

```python
from sqlty import SQL

# error: [narrow-type] "SQL[tuple[int, str]] should be SQL[tuple[int, str | None]]"
query = SQL[tuple[int, str]]("--sql\nSELECT id, email FROM users")
```

[Open in playground](https://sqlty.kuncar.dev/playground/#eJw1jUsOgjAURbfy0pEksAGNAyRPYwQ_pQMJdWCgYBNooS0DYty7NMbh_Z37JlZPphJkDaQxugc7dm4G2Q_aOMhvKVdcjZMwM2y9LN00dKKUyoVgnXk8VpxE0TLiXOWYYsJA1iGI_ik72NNLBpMVxnIScEVCILZ6LZl_SyjGDIHFuxR_JVjJGo5nhgekcKXHLKYFnLD44xjeWbDxlFo-O1E5jxm0da0R1tuVVo1svUs-X3IeRJA)

`sqlty check --fix .` updates the type, and your type checker finds every
caller that now needs a `None` check. `narrow-type` is an error, so CI fails on
it; an annotation that is only wider than the rows, such as `str | None` for a
column made `NOT NULL`, is a `stale-type` warning
([CI](https://sqlty.kuncar.dev/recipes/ci/)). For rolling deploys,
`sqlty breaking --against origin/main` exits 1 when old code breaks on the new
schema or new code on the old one
([Breaking schema changes](https://sqlty.kuncar.dev/guide/breaking-changes/)).

### A row type that doesn't match its query

```python
from typing import TypedDict
from sqlty import SQL

class User(TypedDict):
    id: str
    name: str

# error: [column-type-mismatch] "User.id is str but query column 'id' infers int"
query = SQL[User]("--sql\nSELECT id::INTEGER, name::TEXT FROM users")
```

`TypedDict`, `NamedTuple`, dataclasses and Pydantic models are all checked
([Row types](https://sqlty.kuncar.dev/guide/row-types/)).

### Wrong parameters, misspelled columns

```toml
[tool.sqlty]
dialect = "sqlite"
schema = "schema.sql"

[tool.sqlty.rules]
unknown-column = "warn"
```

`schema.sql`:

```sql
CREATE TABLE users (id INTEGER PRIMARY KEY, email TEXT);
```

```python
import sqlite3
from sqlty import SQL

conn = sqlite3.connect("app.db")

# error: [param-count-mismatch] "query has 1 parameter, the call passes 2"
conn.execute(SQL[tuple[str | None]]("--sql\nSELECT email FROM users WHERE id = ?"), (1, 2))

# error: [unknown-column] "column `emial` does not exist in `users`"
conn.execute("--sql\nSELECT emial FROM users")
```

`?`, `$1`, `%s` and `:name` placeholders are checked on sqlite3, aiosqlite,
psycopg, asyncpg and rustmy calls ([Parameters](https://sqlty.kuncar.dev/guide/parameters/)).
These are the mistakes coding agents make: every problem is one
`file:line: [rule] message` line and a non-zero exit code they can act on, and
the [sqlty skills](https://sqlty.kuncar.dev/recipes/agents/) teach
them the conventions. In Claude Code, `/plugin install sqlty --marketplace jirikuncar/sqlty`
installs them.

## Get started

```bash
uv add "sqlty[psycopg]"        # or: pip install sqlty; the extra adds the psycopg helpers
printf '%s\n' 'q = "--sql\nSELECT id::INTEGER, name::TEXT FROM users"' > queries.py
sqlty check .                  # report drift and mismatches
sqlty rewrite -v .             # optional: q = SQL[tuple[int, str]]("--sql\n...")
sqlty strip .                  # undo: back to plain strings
```

`rewrite` and `strip` only touch the wrapper, never the SQL, so you can adopt
`SQL[T]` one module at a time and back out. New project:
[Quickstart](https://sqlty.kuncar.dev/quickstart/). Existing codebase:
[Migration](https://sqlty.kuncar.dev/recipes/migration/), starting
with `pg_dump --schema-only app > schema.sql`.

## Python versions

The package needs Python 3.14 or later: your code imports `SQL[T]` from it. To check
a project on an older Python, run the native executable, which needs no Python:
`npx @sqlty/cli check` or `brew install jirikuncar/sqlty/sqlty`
([Installation](https://sqlty.kuncar.dev/installation/python/)).

## Why not sqlc, an ORM or a row factory?

- **sqlc** generates query functions from separate `.sql` files. sqlty keeps the SQL
  inline, next to the code that runs it, with no generated modules
  ([SQLTy vs sqlc](https://sqlty.kuncar.dev/vs-sqlc/)).
- **SQLAlchemy and other ORMs** replace SQL with a Python API. sqlty checks the SQL
  you already write ([SQLTy vs SQLAlchemy](https://sqlty.kuncar.dev/vs-sqlalchemy/)).
- **psycopg row factories** such as `class_row(User)` build rows from a class kept in
  sync by hand. With `SQL[User]`, sqlty checks `User` against the query and the schema.

Languages: [Python](https://sqlty.kuncar.dev/installation/python/), [TypeScript and JavaScript](https://sqlty.kuncar.dev/installation/typescript/),
[Go](https://sqlty.kuncar.dev/installation/go/) (preview). Source and other packages:
[github.com/jirikuncar/sqlty](https://github.com/jirikuncar/sqlty). MIT
[License](https://github.com/jirikuncar/sqlty/blob/main/LICENSE).
