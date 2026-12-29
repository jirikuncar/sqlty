---
description: "How to find schema changes that break a rolling deploy with sqlty breaking: old code on the new schema, new code on the old schema, before you migrate."
---

# Breaking schema changes

```bash
sqlty breaking --against origin/main
```

During a rolling deploy, the code of one revision runs against the schema of
another. `sqlty breaking` checks both mixes before you deploy:

| Direction | Checks | Happens when you |
|-----------|--------|------------------|
| backward | the queries of `--against` on the schema of `--head` | migrate first: old code, new schema |
| forward | the queries of `--head` on the schema of `--against` | deploy first: new code, old schema |

`--against` is the baseline revision: a branch, tag, SHA or `HEAD~1`, or a
file ([Baselines without git history](#baselines-without-git-history)). `--head`
is the new one, the working tree by default (uncommitted changes included).
`--direction backward` or `forward` runs one check; both run by default.

Each revision is read as `sqlty check` reads it: its own `pyproject.toml`,
`schema` and Python files. A revision other than the working tree is checked out
into a temporary `git worktree`, removed afterwards, so your working tree is
never touched.

`sqlty breaking` exits 0 when both mixes are compatible, 1 when a change breaks
one of them with an `error` diagnostic, and 2 on an error such as an unknown
revision. A `warn` finding is printed but does not fail the run. `--output-format json`
prints the findings as a JSON array, each with its `direction` and the baseline it
was checked `against`, `github` as GitHub Actions annotations, and `sarif` as a
SARIF log for [GitHub code scanning](../recipes/ci.md#github-code-scanning).

## What it reports

Only what the other schema breaks: a diagnostic a query already gets against its
own schema is not repeated. The rules and severities are the ones `sqlty check`
uses. By default `unknown-table`, `unknown-column`, `ambiguous-column` and
[`insert-missing-column`](../reference/rules/insert-missing-column.md) are errors,
and `unknown-function` and `unknown-type` warnings, so a name that no longer
resolves is reported wherever the query reads it: the select list, `WHERE`,
`JOIN ... ON`, and what `INSERT`, `UPDATE` and `DELETE` write. A rule you set to
`ignore`, for all files or in an override, stays off: a function of an extension
the schema does not declare is no breaking change. A row type annotation that no longer fits is reported by the usual
[row type checks](row-types.md).

The examples below check code written for `schema.sql` against `against.sql`.

## Backward: old code, new schema

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT NOT NULL, bio TEXT, nick TEXT NOT NULL DEFAULT '');
CREATE TABLE sessions (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL);
```

### A dropped table or column

`against.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT NOT NULL, nick TEXT NOT NULL DEFAULT '');
```

```python
from sqlty import SQL

# error: [unknown-column] "column `bio` does not exist in `users`"
bios = SQL[tuple[str | None]]("--sql\nSELECT bio FROM users")
# error: [unknown-table] "table `sessions` is not defined in the schema"
purge = "--sql\nDELETE FROM sessions WHERE user_id = %s"
# error: [unknown-column] "column `bio` does not exist in `users`"
clear = "--sql\nUPDATE users SET nick = '' WHERE bio IS NULL"
```

### A renamed column

`against.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email_address TEXT NOT NULL, bio TEXT, nick TEXT NOT NULL DEFAULT '');
CREATE TABLE sessions (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL);
```

```python
from sqlty import SQL

# error: [unknown-column] "column `email` does not exist in `users`"
emails = SQL[tuple[str]]("--sql\nSELECT email FROM users")
```

### Queries in `.sql` files

The files [`queries`](sql-files.md) names are compared too, query by query:

`against.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT NOT NULL, nick TEXT NOT NULL DEFAULT '');
CREATE TABLE sessions (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL);
```

```sql
-- name: get-bio^
-- error: [unknown-column] "column `bio` does not exist in `users`"
SELECT bio FROM users WHERE id = :id;
```

### A new NOT NULL column without a default

An `INSERT` written before the column existed does not set it:

`against.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT NOT NULL, bio TEXT, nick TEXT NOT NULL DEFAULT '', name TEXT NOT NULL);
CREATE TABLE sessions (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL);
```

```python
# error: [insert-missing-column] "INSERT into `users` leaves out `name`, which is NOT NULL and has no default"
signup = "--sql\nINSERT INTO users (email) VALUES (%s)"
```

### A column that may now be NULL

`against.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT, bio TEXT, nick TEXT NOT NULL DEFAULT '');
CREATE TABLE sessions (id INTEGER PRIMARY KEY, user_id INTEGER NOT NULL);
```

```python
from sqlty import SQL

# error: [narrow-type] "SQL[tuple[str]] should be SQL[tuple[str | None]]"
emails = SQL[tuple[str]]("--sql\nSELECT email FROM users")
```

## Forward: new code, old schema

`schema.sql` is now the new schema, and `against.sql` the old one.

```toml
[tool.sqlty]
schema = "schema.sql"
```

`schema.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT NOT NULL, handle TEXT);
CREATE TABLE teams (id SERIAL PRIMARY KEY, title TEXT NOT NULL);
```

`against.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT NOT NULL);
```

A query that reads a column or table the old schema doesn't have yet fails until
the migration runs:

```python
from sqlty import SQL

# error: [unknown-column] "column `handle` does not exist in `users`"
handles = SQL[tuple[str | None]]("--sql\nSELECT handle FROM users")
# error: [unknown-table] "table `teams` is not defined in the schema"
teams = SQL[tuple[str]]("--sql\nSELECT title FROM teams")
# error: [unknown-column] "column `handle` does not exist in `users`"
claim = "--sql\nUPDATE users SET handle = %s WHERE id = %s"
```

A query that works with both schemas is not reported:

```python
from sqlty import SQL

# error:
emails = SQL[tuple[str]]("--sql\nSELECT email FROM users")
```

### Rules about the code

[`stale-rewrite`](../reference/rules/stale-rewrite.md) and
[`unused-ignore`](../reference/rules/unused-ignore.md) judge the code, not the
schema change, so they are not reported. Below, the old schema can type the marked
string and leaves the suppression unused, and neither is a breaking change.

`schema.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT NOT NULL);
```

`against.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT NOT NULL, bio TEXT);
```

```python
# error:
bios = "--sql\nSELECT bio FROM users"  # sqlty: ignore[unknown-column]
```

### A column that may now be NULL

Code annotated `str | None` for a column the new schema makes nullable reads the
`str` rows of the old schema too. An annotation wider than the other schema's rows
is not reported, though `sqlty check` against the old schema would report it as
[`stale-type`](../reference/rules/stale-type.md).

`schema.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT);
```

`against.sql`:

```sql
CREATE TABLE users (id SERIAL PRIMARY KEY, email TEXT NOT NULL);
```

```python
from sqlty import SQL

# error:
emails = SQL[tuple[str | None]]("--sql\nSELECT email FROM users")
```

## Migrations that lock tables

A migration that is compatible with both revisions can still take a table down
while it runs. With the `postgres` dialect, `sqlty breaking` also judges each
statement of the schema files that the baseline does not have, in the order the
files are read: what it locks on a table that already has rows, and what fails.
A table the new statements create is empty, so it is not reported until rows
are copied into it: `INSERT ... SELECT`, `COPY ... FROM`, `MERGE` or
`CREATE TABLE ... AS` without `WITH NO DATA`. Migrations of other dialects are not judged,
`cockroachdb` included: it builds every index online.

[Zero-downtime PostgreSQL migrations](../migration-safety.md) lists every
migration rule, grouped by what it prevents, and compares them with Squawk.

`against.sql`:

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT NOT NULL);
```

```sql migration
-- error: [missing-lock-timeout] "ACCESS EXCLUSIVE lock on `users` blocks reads and writes, and without `SET lock_timeout` first"
ALTER TABLE users ADD COLUMN token UUID DEFAULT gen_random_uuid(); -- sqlty: ignore[table-rewrite]
-- error: [missing-concurrently] "SHARE lock on `users` blocks writes until the index is built"
CREATE INDEX users_email ON users (email);
```

A comment alone on its line above a statement drops its findings too, with
`--` or `/* ... */` comment lines between them but no blank line:

```sql migration
-- sqlty: ignore[missing-lock-timeout]
ALTER TABLE users ADD COLUMN token UUID DEFAULT gen_random_uuid(); -- sqlty: ignore[table-rewrite]
```

The findings name the migration and the baseline:

```text
migrations/0042_index.sql:2: [missing-concurrently] SHARE lock on `users` blocks writes until the index is built: create it `CONCURRENTLY` (migration: a statement the working tree runs that origin/main does not have)
```

Only the files of [`migrations`](../reference/configuration.md#migrations) are
judged: the migrations themselves, or the SQL a migration tool writes for them, such
as `alembic upgrade head --sql > db/migrations.sql`. `schema` is the current state,
such as a `pg_dump --schema-only` split into one file per table: it gives the types
and is never judged: `schema = "db/schema"` and `migrations = "db/migrations"`.

| Configured | Types from | Judged |
|---|---|---|
| `schema` only | `schema` | nothing, and `breaking` says so for PostgreSQL |
| `migrations` only | `migrations`, replayed in order | the new statements of `migrations` |
| both | `schema` | the new statements of `migrations`, as with `migrations` only |

A directory or glob is read in natural order, so `V2__init.sql` runs before
`V10__index.sql`. Leave down migrations in their own files out with the path, such as
`db/migrations/*.up.sql` for golang-migrate. In a goose or dbmate file, a deploy runs only
the up sections, so SQLTy reads only those: the statements after `-- +goose Down` or in
`-- migrate:down` are neither judged nor replayed for types. A statement is new when the baseline's
`migrations` lack it, and it is judged against those migrations alone, never `schema`:
a table no migration creates counts as one that exists. A baseline without
`migrations`, such as the commit that adds the key, a snapshot saved before it or a
schema file, judges nothing.
The statements are judged in every `--direction`.

A `[tool.sqlty.databases]` entry that sets `schema` or `migrations` takes neither
from `[tool.sqlty]`; an entry that sets neither types its queries like the top level
but judges no migration.

Every `migrations` of the configuration is judged, each entry of
`[tool.sqlty.databases]` included, and a migration takes the severities of
`rules` with the `overrides` its own path matches. A schema that several
configurations name is judged once, at the strictest severity of each rule among
them, and a migration that several schemas list is reported once per statement.
The `include` globs are relative to the directory of the configuration that names
them, so no glob matches migrations outside that directory: for those, set `rules`
in the configuration, or use an override without `include`.
For example:

```toml
[[tool.sqlty.overrides]]
include = ["migrations/**"]

[tool.sqlty.overrides.rules]
missing-concurrently = "error"
```

Each migration is judged against the migrations the baseline gives every file of
the head checked against its database, or the baseline's database of the same name
when no file is. A snapshot records the databases of the directories of the files it
checked.

### Migrations a tool runs in a transaction

Most migration tools don't run a file statement by statement, so PostgreSQL may refuse a
statement that works in `psql`, and locks last to the end of the file.

| File | How SQLTy judges it |
|---|---|
| goose | each file in a transaction, unless it has a `-- +goose NO TRANSACTION` line; then statement by statement, but statements on one line or in one `StatementBegin` block as one query |
| dbmate | each `-- migrate:up` section in a transaction; with `transaction:false`, as one query |
| `migration-tool = "sqlx"` | each file in a transaction; one that starts with `-- no-transaction`, as one query |
| `migration-tool = "golang-migrate"` | each file as one query |
| any other | statement by statement, following `BEGIN` and `COMMIT` |

goose and dbmate files carry their markers, so they need no key. For sqlx and golang-migrate,
set [`migration-tool`](../reference/configuration.md#migration-tool). PostgreSQL runs one
query of several statements as a transaction, so a statement such as
`CREATE INDEX CONCURRENTLY` works there only alone, without a `SET lock_timeout` above it:

```toml
[tool.sqlty]
migration-tool = "golang-migrate"
```

```text
migrations/0042_index.sql:2: [concurrently-in-transaction] PostgreSQL refuses `CONCURRENTLY` inside a transaction block, and golang-migrate sends this file as one query, which runs as a transaction: keep the statement alone in its file (migration: a statement the working tree runs that origin/main does not have)
```

With golang-migrate's `x-multi-statement=true`, each statement runs on its own: leave the key
unset.

## Baselines without git history

```bash
# At release time
sqlty breaking --save .sqlty/releases/v1.4.json

# In every pull request
sqlty breaking --against .sqlty/releases/
```

`--save PATH` writes a snapshot of `--head`: its Python and query files, the settings each
is checked with, and its schema. `--against` reads a snapshot as it reads the
revision it was saved from, so the release stays a baseline after its history is
rewritten, in a shallow clone, or when it was never a commit.

`--against` takes a path that exists instead of a revision:

| Baseline | Backward | Forward |
|----------|----------|---------|
| a git revision | yes | yes |
| a snapshot (`.json`) | yes | yes |
| a directory of snapshots | each snapshot | each snapshot |
| a schema `.sql` file, or a directory of them | no, it has no queries | yes |

A directory of snapshots checks every version in it, named after its file. Keep a
snapshot for each version that may still run, during a rolling or on-premises
deploy or a rollback window, and remove it when that version is gone:

```text
app/q.py:2: [unknown-column] column `bio` does not exist in `users` (backward: the queries of v1.3 against the schema of the working tree)
```

A schema file, such as the output of `pg_dump --schema-only` in CI, has no
queries, so it is only checked forward: the new queries against that schema.

A snapshot saved by SQLTy 0.10 or older lists the [`types`](../reference/configuration.md#types)
by name, not in the order of the configuration. Save it again if foreign keys tie one column to
two of them.

!!! note "A snapshot holds source code"
    A snapshot holds the full text of every checked Python and query file. Commit it where the
    code may be read, or store it as a CI artifact.

## Expand and contract

To change a schema without breaking either mix, split the change into pull
requests that each pass `sqlty check` and `sqlty breaking` in both directions.
Renaming `users.name` to `display_name`:

| Pull request | Schema | Code |
|--------------|--------|------|
| 1. Widen the code | unchanged | annotate `name` as `str \| None`, with `# sqlty: ignore[stale-type]` |
| 2. Expand the schema | add `display_name`, nullable or with a `DEFAULT`; relax `name` to nullable | drop the `ignore` |
| 3. Expand the code | unchanged | write both columns, read `display_name` |
| 4. Migrate the data | backfill `display_name` | unchanged |
| 5. Contract the code | unchanged | read and write only `display_name` |
| 6. Contract the schema | drop `name`; make `display_name` `NOT NULL` | `sqlty check --fix` narrows `display_name` to `str` |

The order matters:

- **Widen the code before the schema.** Relaxing `NOT NULL` makes the old code's
  `SQL[tuple[str]]` wrong for the new schema, which the backward check reports. Code
  annotated `str | None` reads the rows of both schemas, so ship it first. Against
  the old schema, `stale-type` says the annotation could be `str`: suppress it on
  that line until the schema changes, then remove the suppression, which
  [`unused-ignore`](../reference/rules/unused-ignore.md) reminds you of. `sqlty breaking`
  doesn't report an annotation wider than the other schema's rows.
- **Schema before the code that uses it.** Code that writes `display_name` in the
  same pull request that adds it fails the forward check: the new code runs against
  the old schema if it deploys first. If your migrations always run before the
  deploy, `--direction backward` checks only that mix and accepts them together.
- **Contract the code before the schema.** An `INSERT` that leaves out a column
  which is still `NOT NULL` fails at runtime. Turn on
  [`insert-missing-column`](../reference/rules/insert-missing-column.md) so
  `sqlty check` reports it against the pull request's own schema.

[Migration](../recipes/migration.md#schema-changes-in-ci) shows how to run
`sqlty breaking` in CI.
