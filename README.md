<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-dark.svg">
    <img src="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/sqlty-wordmark-light.svg" alt="SQLTy" width="300">
  </picture>
</h1>

[![PyPI](https://img.shields.io/pypi/v/sqlty.svg)](https://pypi.org/project/sqlty/)
[![Tests](https://github.com/jirikuncar/sqlty/actions/workflows/tests.yml/badge.svg)](https://github.com/jirikuncar/sqlty/actions/workflows/tests.yml)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](https://opensource.org/licenses/MIT)

Your SQL already knows its types. SQLTy tells your code.

A type checker and linter for raw SQL in Python, TypeScript and Go, like SQLx
without a database. sqlty reads row and parameter types from your SQL and schema,
and lints each query for the mistakes the database accepts: joins that inflate totals, writes without a
`WHERE`, tenant queries without the tenant filter, migrations that lock tables.
It checks on every commit, so a migration that changes a column is caught in
review, not in production.

**Try it in your browser: [Playground](https://sqlty.kuncar.dev/playground/)** ·
**Documentation: [sqlty.kuncar.dev](https://sqlty.kuncar.dev/)**

<p align="center">
  <img src="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/demo.gif" alt="A terminal session: sqlty rewrite adds the row type to a query, a migration makes email nullable, sqlty check --fix updates the type and mypy reports the line that would crash" width="720">
  <br>
  <em>A migration makes <code>email</code> nullable. sqlty and mypy find the code that would crash.</em>
  (<a href="https://github.com/jirikuncar/sqlty/blob/main/docs/assets/demo.tape">view source</a>)
</p>

**Fits if** you write raw SQL against PostgreSQL, SQLite or MySQL, with a schema
dump or SQL migrations in the repository.

| | |
|---|---|
| SQL it reads | Python string literals, queries built in `if`/`else` branches ([preview](https://sqlty.kuncar.dev/guide/query-variants/)), [`.sql` files](https://sqlty.kuncar.dev/guide/sql-files/) (aiosql, PugSQL, sqlc), [TypeScript and JavaScript templates](https://sqlty.kuncar.dev/recipes/eslint/), [Go `sqlty.SQL[R, P]`](https://sqlty.kuncar.dev/recipes/go/) (preview), [migrations](https://sqlty.kuncar.dev/migration-safety/) |
| Python | `sqlty check` on code for Python 3.12 to 3.15, also with the native executable; `SQL[T]` needs the `sqlty` package, Python 3.12+ |
| Lint | [over 80 rules for database apps](https://sqlty.kuncar.dev/linting/), from `select-star` and `unknown-column` to join fan-out and migration locks; sqruff's style rules through the `sqruff` rule |
| Editors | [VS Code extension](https://marketplace.visualstudio.com/items?itemName=jirikuncar.sqlty) (also on [Open VSX](https://open-vsx.org/extension/jirikuncar/sqlty) for Cursor and VSCodium): diagnostics, quick fixes, completion, hover and SQL syntax highlighting in `--sql` strings; the same language server in a [Zed extension](https://sqlty.kuncar.dev/recipes/zed/) and for Neovim, Vim, Helix and Emacs |
| Not read | dbt or Jinja templates, SQL assembled from arbitrary runtime strings |

> **Beta.** APIs and configuration may change before 1.0. Feedback welcome in
> [GitHub Issues](https://github.com/jirikuncar/sqlty/issues).

## Languages

| Language | Install | What it checks |
|----------|---------|----------------|
| [Python](https://github.com/jirikuncar/sqlty/tree/main/python#readme) | `uvx sqlty check .` or `uv add sqlty` | Query strings marked `--sql`, `SQL[T]` row types for mypy, Pyright and ty, driver call parameters |
| [TypeScript and JavaScript](https://github.com/jirikuncar/sqlty/tree/main/npm/eslint-plugin#readme) | `npm install --save-dev @sqlty/eslint-plugin` | `sql` templates of postgres.js and node-postgres, row type as the type argument |
| [Go](https://github.com/jirikuncar/sqlty/tree/main/go#readme) (preview) | `sqlty-vet` under `go vet` | `sqlty.SQL[R, P]` queries, pgx, `database/sql`, sqlx and scany calls |
| `.sql` files and migrations | `npx @sqlty/cli check` or `brew install jirikuncar/sqlty/sqlty` | Named queries (aiosql, PugSQL, sqlc) and migration safety, with no Python |

Step by step: [Python](https://sqlty.kuncar.dev/installation/python/),
[TypeScript and JavaScript](https://sqlty.kuncar.dev/installation/typescript/),
[Go](https://sqlty.kuncar.dev/installation/go/) (preview).

Each catches the same mistakes, from one schema:

- **Drift:** a migration makes `email` nullable, and every query and row type that
  assumed it was set is reported.
- **Wrong rows and parameters:** a row type that doesn't match its query, a misspelled
  column, a parameter count or type the query doesn't take.
- **Mistakes the database accepts:** joins that inflate totals, `UPDATE` without
  `WHERE`, `NULL` into a `NOT NULL` column, tenant queries without the tenant filter
  ([SQL linting](https://sqlty.kuncar.dev/linting/)).
- **Migrations that lock or fail:** blocking `ALTER TABLE`, unsafe defaults
  ([Migration safety](https://sqlty.kuncar.dev/migration-safety/)).

Every problem is one `file:line: [rule] message` line and a non-zero exit code, which
CI and coding agents can act on; the [sqlty skills](https://sqlty.kuncar.dev/recipes/agents/)
teach agents the conventions. In Claude Code,
`/plugin install sqlty --marketplace jirikuncar/sqlty` installs them.

## Why SQLTy

- **No database at check time.** SQLx, PgTyped and SafeQL ask a running database for
  types; sqlty reads your schema files, so the check runs in CI, pre-commit and an
  agent's sandbox.
- **SQL stays inline.** sqlc generates code from separate `.sql` files; sqlty checks
  the query where it is written.
- **Plain SQL, no ORM.** Nothing to learn beyond the SQL you already write.

[Alternatives](https://sqlty.kuncar.dev/alternatives/) compares it with each.

## In the editor

The [VS Code extension](https://marketplace.visualstudio.com/items?itemName=jirikuncar.sqlty) (`jirikuncar.sqlty`, also on
[Open VSX](https://open-vsx.org/extension/jirikuncar/sqlty)) shows `sqlty check` as you type, with quick
fixes, completion of tables and columns, and hover. It highlights strings marked `--sql`
as SQL, with no server needed, and colors the names in `.sql` query files by what they
are in the schema. [Zed](https://sqlty.kuncar.dev/recipes/zed/), Neovim, Vim, Helix and Emacs use the
same `sqlty server` ([Editors](https://sqlty.kuncar.dev/recipes/editors/)).

<p align="center">
  <img src="https://raw.githubusercontent.com/jirikuncar/sqlty/main/docs/assets/vscode-demo.gif" alt="VS Code: adding email to a --sql query, saving formats it and fixes its row type; making email nullable in schema.sql flags the query, and the quick fix adds | None; typing u. completes the columns of users" width="720">
</p>

Not a fit for ORM query builders, SQL assembled from arbitrary runtime strings, dbt or
Jinja templates, or runtime validation.

## Training

Team training on typed raw SQL, from the first `sqlty check` to typed queries
checked in CI: [sqlty@kuncar.dev](mailto:sqlty@kuncar.dev?subject=SQLTy%20training).

## About

The engine is Rust ([sqlparser-rs](https://github.com/apache/datafusion-sqlparser-rs)
via [PyO3](https://pyo3.rs)), with wheels and native executables for Linux, macOS and Windows. SQLTy is
developed with AI coding agents, mainly Claude Code; every change is reviewed by
a maintainer (see the
[AI-assisted contributions](https://github.com/jirikuncar/sqlty/blob/main/CONTRIBUTING.md#ai-assisted-contributions)
policy). [Contributing](https://github.com/jirikuncar/sqlty/blob/main/CONTRIBUTING.md) ·
[Credits](https://sqlty.kuncar.dev/credits/) ·
MIT [License](https://github.com/jirikuncar/sqlty/blob/main/LICENSE).
