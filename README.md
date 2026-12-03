<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-dark.svg">
    <img src="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-light.svg" alt="SQLTy" width="300">
  </picture>
</h1>

[![PyPI](https://img.shields.io/pypi/v/sqlty.svg)](https://pypi.org/project/sqlty/)
[![Python 3.14+](https://img.shields.io/badge/python-3.14+-blue.svg)](https://www.python.org/downloads/)
[![Tests](https://github.com/jirikuncar/sqlty/actions/workflows/tests.yml/badge.svg)](https://github.com/jirikuncar/sqlty/actions/workflows/tests.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

Your SQL already knows its types. SQLTy tells Python.

A type checker and linter for raw SQL, with no ORM or database connection. sqlty
reads row and parameter types from your SQL and schema, and lints each query for
the mistakes the database accepts: joins that inflate totals, writes without a
`WHERE`, tenant queries without the tenant filter, migrations that lock tables.
It checks on every commit, so a migration that changes a column is caught in
review, not in production.

<p align="center">
  <img src="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/demo.gif" alt="A terminal session: sqlty rewrite adds the row type to a query, a migration makes email nullable, sqlty check --fix updates the type and mypy reports the line that would crash" width="720">
  <br>
  <em>A migration makes <code>email</code> nullable. sqlty and mypy find the code that would crash.</em>
  (<a href="https://github.com/jirikuncar/sqlty/blob/main/docs/assets/demo.tape">view source</a>)
</p>

**Documentation: [sqlty.kuncar.dev](https://sqlty.kuncar.dev/)** ·
**Try it in your browser: [Playground](https://sqlty.kuncar.dev/playground/)**

**Fits if** you write raw SQL against PostgreSQL, SQLite or MySQL, with a schema
dump or SQL migrations in the repository. Rows are typed end to end with psycopg 3;
with other drivers sqlty checks the query and its parameters, and you annotate what
the cursor returns ([Drivers](https://sqlty.kuncar.dev/guide/drivers-and-orms/)).

| | |
|---|---|
| SQL it reads | Python string literals, queries built in `if`/`else` branches ([preview](https://sqlty.kuncar.dev/guide/query-variants/)), [`.sql` files](https://sqlty.kuncar.dev/guide/sql-files/) (aiosql, PugSQL, sqlc), [TypeScript and JavaScript templates](https://sqlty.kuncar.dev/recipes/eslint/), [Go `sqlty.SQL[R, P]`](https://sqlty.kuncar.dev/recipes/go/) (preview), [migrations](https://sqlty.kuncar.dev/migration-safety/) |
| Python | 3.14+ for the `sqlty` package; the native executable (Homebrew, `npx @sqlty/cli`) needs no Python and runs `sqlty check` on code for any Python 3; `SQL[T]` annotations need the package |
| Lint | [over 80 rules for database apps](https://sqlty.kuncar.dev/linting/), from `select-star` and `unknown-column` to join fan-out and migration locks; sqruff's style rules through the `sqruff` rule |
| Editors | [VS Code extension](https://marketplace.visualstudio.com/items?itemName=jirikuncar.sqlty) (also on [Open VSX](https://open-vsx.org/extension/jirikuncar/sqlty) for Cursor and VSCodium): diagnostics, quick fixes, completion, hover and SQL syntax highlighting in `--sql` strings; the same language server for Neovim, Vim, Helix and Emacs |
| Not read | dbt or Jinja templates, SQL assembled from arbitrary runtime strings |

> **Beta.** APIs and configuration may change before 1.0. Feedback welcome in
> [GitHub Issues](https://github.com/jirikuncar/sqlty/issues).

## How it works

Drivers return rows of `Any`, so nothing ties a query's columns to the code
that reads them. Start a query with `--sql` and a newline, and
`sqlty rewrite .` adds the row type inferred from your `CREATE TABLE`
statements:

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
pip install "sqlty[psycopg]"   # or: uv add sqlty; the extra adds the psycopg helpers
printf '%s\n' 'q = "--sql\nSELECT id::INTEGER, name::TEXT FROM users"' > queries.py
sqlty rewrite -v .             # q = SQL[tuple[int, str]]("--sql\n...")
sqlty check .                  # report drift and mismatches
sqlty strip .                  # undo: back to plain strings
```

`rewrite` and `strip` only touch the wrapper, never the SQL, so you can adopt
sqlty one module at a time and back out. New project:
[Quickstart](https://sqlty.kuncar.dev/quickstart/). Existing codebase:
[Migration](https://sqlty.kuncar.dev/recipes/migration/), starting
with `pg_dump --schema-only app > schema.sql`.

Languages: [Python](https://sqlty.kuncar.dev/installation/python/), [TypeScript and JavaScript](https://sqlty.kuncar.dev/installation/typescript/),
[Go](https://sqlty.kuncar.dev/installation/go/) (preview).

## In the editor

The [VS Code extension](https://marketplace.visualstudio.com/items?itemName=jirikuncar.sqlty) (`jirikuncar.sqlty`, also on
[Open VSX](https://open-vsx.org/extension/jirikuncar/sqlty)) shows `sqlty check` as you type, with quick
fixes, completion of tables and columns, and hover. It highlights strings marked `--sql`
as SQL, with no server needed, and colors the names in `.sql` query files by what they
are in the schema. Neovim, Vim, Helix and Emacs use the same `sqlty server`
([Editors](https://sqlty.kuncar.dev/recipes/editors/)).

<p align="center">
  <img src="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/vscode-demo.gif" alt="VS Code: adding email to a --sql query, saving formats it and fixes its row type; making email nullable in schema.sql flags the query, and the quick fix adds | None; typing u. completes the columns of users" width="720">
</p>

Not a fit for ORM query builders, SQL assembled from arbitrary runtime strings, dbt or
Jinja templates, or runtime validation;
[Why SQLTy?](https://sqlty.kuncar.dev/motivation/) compares it with
sqlc, sqlx, PgTyped and others.

## Training

Team training on typed raw SQL, from the first `sqlty rewrite` to typed queries
checked in CI: [sqlty@kuncar.dev](mailto:sqlty@kuncar.dev?subject=SQLTy%20training).

## About

The engine is Rust ([sqlparser-rs](https://github.com/apache/datafusion-sqlparser-rs)
via [PyO3](https://pyo3.rs)), with wheels for Linux, macOS and Windows. SQLTy is
developed with AI coding agents, mainly Claude Code; every change is reviewed by
a maintainer (see the
[AI-assisted contributions](https://github.com/jirikuncar/sqlty/blob/main/CONTRIBUTING.md#ai-assisted-contributions)
policy). [Contributing](https://github.com/jirikuncar/sqlty/blob/main/CONTRIBUTING.md) ·
[Credits](https://sqlty.kuncar.dev/credits/) ·
MIT [License](https://github.com/jirikuncar/sqlty/blob/main/LICENSE).
