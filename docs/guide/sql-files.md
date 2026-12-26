---
title: "Type-check queries in .sql files"
description: How to type-check named queries in .sql files used with aiosql, PugSQL or sqlc, with the same SQLTy rules as for queries in Python strings.
---

# Queries in `.sql` files

```toml
[tool.sqlty]
schema = "schema.sql"
queries = ["sql/**/*.sql"]
```

`schema.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, name TEXT NOT NULL, email TEXT NOT NULL);
```

`sqlty check` reads the named queries of the `.sql` files `queries` matches, and
runs the same rules on them as on queries in Python strings. Projects that keep
SQL in files, loaded with [aiosql](https://nackjicholson.github.io/aiosql/defining-sql-queries.html),
[PugSQL](https://pugsql.org) or shared with [sqlc](https://docs.sqlc.dev/en/latest/reference/query-annotations.html)
or [PgTyped](https://pgtyped.dev/docs/sql-file),
get their misspelled columns and unknown tables reported:

```sql
-- name: get-user-by-email^
-- error: [unknown-column] "column `emial` does not exist in `users`; did you mean `email`?"
SELECT id, name, emial FROM users WHERE email = :email;
```

```text
sql/users.sql:3: [unknown-column] column `emial` does not exist in `users`; did you mean `email`?
```

`queries` is kept apart from `schema`, so a migration in `schema` is never read as a query. It
takes files, directories (every `*.sql` under them) and globs, relative to the
configuration file, as `schema` does. `sqlty check sql/` checks the query files
under `sql/`; a `.sql` file `queries` does not match is not checked.

## Headers

Each file's first header picks its format; `query-format` fixes one instead. A
query runs from the line after its header to the next header. Text before the
first header is no query.

| `query-format` | Header | Query name |
|----------------|--------|------------|
| `aiosql` | `-- name: get-user^` | `get_user`: `-` reads as `_` |
| `sqlc` | `-- name: GetUser :one` | `GetUser` |
| `pugsql` | `-- :name get_user :one` | `get_user` |
| `pgtyped` | `/* @name GetUser */` | `GetUser` |
| `file` | none | the file name: one query per file, as Squirrel and Prisma TypedSQL keep them |
| `auto` (default) | the first header found | |

A query of several statements, such as an aiosql script (`-- name: reset#`),
has each statement checked. `:name` and `$1` are parameters, as in Python
strings, and so are the placeholders of each format:

| Format | Placeholder | Parameter |
|--------|-------------|-----------|
| `sqlc` | `@name`, `sqlc.arg(name)`, `sqlc.narg(name)` | `name` |
| `sqlc` | `sqlc.slice(name)`, only as the list of `IN (...)` | `name`, a list |
| `aiosql` | `:user.email` | attribute `email` of `user` |
| `pgtyped` | `:name!` | `name` |
| `pgtyped` | `:user` of `@param user -> (name, email)` | `user.name` and `user.email`, as `(:user.name, :user.email)` |
| `pgtyped` | `:users` of `@param users -> ((name, email)...)` | the same, as one row of `VALUES` |
| any | `IN :name` | `name`, a list |

Placeholders inside strings and comments are left alone.

```sql
-- name: GetUser :one
-- error: [unknown-column] "column `nme` does not exist in `users`; did you mean `name`?"
SELECT id, nme FROM users WHERE id = $1;
```

sqlc's [`sqlc.embed(t)`](https://docs.sqlc.dev/en/latest/howto/embedding.html) is the
row of the table or alias `t` of the `FROM` clause:

```sql
-- name: GetUserTeam :one
-- error: [unknown-table] "`tm` in `sqlc.embed(tm)` is not a table or alias in the FROM clause"
SELECT sqlc.embed(u), sqlc.embed(tm) FROM users u WHERE u.id = $1;
```

## What is checked

The [name rules](../reference/rules.md#rule-groups) (`unknown-table`,
`unknown-column`, `ambiguous-column`, ...),
[`unparsed-query`](../reference/rules/unparsed-query.md),
[`select-star`](../reference/rules/select-star.md) and the rules that read one
query: [`ungrouped-column`](../reference/rules/ungrouped-column.md),
[`rejected-query`](../reference/rules/rejected-query.md),
[`argument-count-mismatch`](../reference/rules/argument-count-mismatch.md),
[`missing-where`](../reference/rules/missing-where.md),
[`chasm-join`](../reference/rules/chasm-join.md),
[`cross-join`](../reference/rules/cross-join.md),
[`insert-missing-column`](../reference/rules/insert-missing-column.md) and
[`insert-value-count`](../reference/rules/insert-value-count.md), with the severities
`[tool.sqlty.rules]` and `overrides` give them. A file has no row types, so the
rules that compare one with the query don't apply.

```sql
-- name: list-users
-- error: [select-star] "SELECT * used — expand to explicit column list"
SELECT * FROM users;
```

`sqlty check --fix` lists the columns in place of the star, without the casts it writes in
Python: `SELECT id, name FROM users`. A star it leaves in Python, such as one in
`RETURNING`, is left here too.

`-- sqlty: ignore` and `-- sqlty: ignore[rule]` silence the diagnostics of their
line, or of the whole statement below when the comment is alone on its line, and
`unused-ignore` reports one that silences nothing:

```sql
-- name: legacy
-- error:
SELECT id, nickname FROM users; -- sqlty: ignore[unknown-column]

-- name: legacy_above
-- sqlty: ignore[unknown-column]
SELECT id, nickname
FROM users;
```

Other comments may sit between the comment and the statement: `--` lines and
lines that are wholly a `/* ... */` comment. A blank line ends it. The comment is
read line by line, so one written inside a string or a dollar-quoted body counts
too.

`--output-format json`, `github` and `sarif` report them like any other
diagnostic, with the line and column in the `.sql` file.

## Inferred types

`sqlty check -v` prints the parameters and row type of each named query, as
`SQL[R, P]` would spell them in Python:

```text
sql/users.sql: get_user_by_email(email: str) -> tuple[int, str, str]
sql/users.sql: delete_user($1: int) -> None
```

`None` is a query without rows, and `unknown` one whose columns are not all
typed: a diagnostic says why. A query of several statements is typed by its
first.

`sqlty breaking` compares the query files of both revisions, as it compares the
Python files: see [Breaking schema changes](breaking-changes.md#queries-in-sql-files).

`sqlty server` publishes the diagnostics of a `.sql` buffer that `queries` names,
as you type. The VS Code extension sends it `sql` files; in Neovim, add `"sql"`
to the client's [`filetypes`](../recipes/editors.md#neovim).
