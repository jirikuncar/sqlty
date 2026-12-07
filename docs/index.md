---
description: "SQLTy type-checks and lints raw SQL in Python, TypeScript and Go: row types, and rules for wrong joins, unsafe writes and migrations, with no database."
---

# SQLTy: type checker and linter for raw SQL { #sqlty .md-visually-hidden }

![SQLTy](assets/sqlty-wordmark-light.svg#only-light){ width="360" height="111" fetchpriority="high" } ![SQLTy](assets/sqlty-wordmark-dark.svg#only-dark){ width="360" height="111" fetchpriority="high" }

Type-checked and linted raw SQL for Python, TypeScript and Go, with no database.
`sqlty check` reads your schema and checks each query where it is written. Its
[lint rules](linting.md) catch what the database accepts and types miss: joins that
inflate totals, writes without a `WHERE`, tenant queries without the tenant filter,
and migrations that lock tables. In Python, `sqlty rewrite` can also write each
query's row type into your source as `SQL[T]`, and `check` keeps it correct. Try it in your
browser, with nothing to install, in the [playground](playground.md).

!!! warning "Beta"
    sqlty is in beta. APIs and configuration may change before 1.0.

## From a raw query to a typed one

Mark a query with `--sql` and cast its columns. Run `sqlty rewrite .`, and
the file becomes what the `rewritten-file` lines show:

```python
query = "--sql\nSELECT id::INTEGER, name::TEXT, created_at::TIMESTAMP FROM users"
# rewritten-file: import datetime
# rewritten-file: from sqlty import SQL
# rewritten-file: query = SQL[tuple[int, str, datetime.datetime]]("--sql\nSELECT id::INTEGER, name::TEXT, created_at::TIMESTAMP FROM users")
```

Each cast becomes a Python type: `INTEGER` is `int`, `TEXT` is `str`,
`TIMESTAMP` is `datetime.datetime` (see the
[type mapping](guide/writing-queries.md#type-mapping)). With a
[schema file](guide/schema-inference.md), the casts are optional.

`SQL[T]` is a `str` subclass. The query still works anywhere a string does,
and editors and type checkers now know the row type.

## Three commands

| Command | What it does |
|---------|--------------|
| `sqlty rewrite .` | Wrap `--sql` strings in `SQL[T](...)` with the inferred type |
| `sqlty check .` | Lint every query against the schema: drift, row types, risky joins and writes |
| `sqlty strip .` | Remove the wrappers, back to plain `--sql` strings |

`rewrite` and `strip` only add or remove the wrapper and its import; the
string itself is never modified. For a file of plain `--sql` strings,
`strip(rewrite(x)) == x`. See the [Quickstart](quickstart.md).

## Features

- **[Row types](guide/row-types.md).** Use `TypedDict`, `NamedTuple`,
  dataclasses or Pydantic models instead of tuples; `sqlty check` validates
  field count, types and names. Closed TypedDicts (PEP 728) are matched by
  key, and subclasses are checked against their bases' openness.
- **[psycopg](guide/psycopg.md).** `execute(conn, SQL[User](...))` returns a
  `Cursor[User]` with the matching row factory; `scalar` fetches one typed
  value; `row_form` returns `T` at runtime.
- **[Schema inference](guide/schema-inference.md).** Read column types from
  `CREATE TABLE` statements for PostgreSQL, SQLite and MySQL.
- **[Magic codec](guide/magic-codec.md).** Files declaring `# coding: sqlty`
  are rewritten when imported, without a rewrite step.
- **[Untyped queries](guide/untyped.md).** Mark queries sqlty cannot type as
  `SQL[UNTYPED]`, which type checkers refuse to treat as a concrete row.
- **[SQL linting](linting.md).** Over 80 rules for database apps: totals a join
  inflates, writes without a `WHERE`, unscoped tenant queries, schema drift and
  migration locks, each with a configurable severity.
- **[Rust engine](reference/engine.md).** SQL parsing, type inference and
  source rewriting in Rust, exposed to Python with PyO3.

## Which features to use

| Approach | Best for |
|----------|----------|
| [Rewrite and check](quickstart.md) | Committed code, CI, teams |
| [Row types](guide/row-types.md) | Named fields, domain objects |
| [Schema inference](guide/schema-inference.md) | Projects with `CREATE TABLE` schemas |
| [Magic codec](guide/magic-codec.md) | Scripts and prototypes |
| [psycopg helpers](guide/psycopg.md) | psycopg 3 code that wants typed rows at runtime |

They combine: a schema plus row types plus the psycopg helpers is the most
complete setup. [Use cases](use-cases.md) describes the situations sqlty is
built for.

## Next steps

1. Try it in the [playground](playground.md).
2. [Install sqlty](installation/index.md).
3. Follow the [Quickstart](quickstart.md).
4. Adding sqlty to an existing project? Read [Migration](recipes/migration.md)
   and [CI and pre-commit](recipes/ci.md).
5. See the diagnostics as you type with the [VS Code extension](recipes/vscode.md).

New to the idea? Start with [Why SQLTy?](motivation.md). Contributing,
testing and architecture are covered in
[DEVELOPMENT.md](https://github.com/jirikuncar/sqlty/blob/main/DEVELOPMENT.md).

## Training

Team training on typed raw SQL, from the first `sqlty rewrite` to typed queries
checked in CI: [sqlty@kuncar.dev](mailto:sqlty@kuncar.dev?subject=SQLTy%20training).

## Example projects

Each directory in
[`examples/`](https://github.com/jirikuncar/sqlty/tree/main/examples) has a
README:

- [`01_quick_start/`](https://github.com/jirikuncar/sqlty/tree/main/examples/01_quick_start):
  rewrite, check and strip on cast queries.
- [`02_schema_inference/`](https://github.com/jirikuncar/sqlty/tree/main/examples/02_schema_inference):
  types from a schema passed with `--schema`.
- [`03_pyproject_config/`](https://github.com/jirikuncar/sqlty/tree/main/examples/03_pyproject_config):
  schema, dialect and rules in `pyproject.toml`.
- [`04_check_and_types/`](https://github.com/jirikuncar/sqlty/tree/main/examples/04_check_and_types):
  row types validated by `sqlty check`.
- [`05_import_style/`](https://github.com/jirikuncar/sqlty/tree/main/examples/05_import_style):
  a custom `import-style`.
- [`06_param_types/`](https://github.com/jirikuncar/sqlty/tree/main/examples/06_param_types):
  parameter types that `sqlty rewrite` writes.
- [`magic_codec/`](https://github.com/jirikuncar/sqlty/tree/main/examples/magic_codec):
  the magic codec.

Run them from a checkout:

```bash
git clone https://github.com/jirikuncar/sqlty.git
cd sqlty && uv sync --all-groups
uv run sqlty check examples/01_quick_start/
uv run sqlty check --schema examples/02_schema_inference/schema.sql examples/02_schema_inference/
uv run python -m sqlty.magic examples/magic_codec/demo.py  # print the decoded source
```
