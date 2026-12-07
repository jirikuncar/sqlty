---
description: Answers to common questions about typing raw SQL in Python, passing parameters safely, formatting queries and using sqlty with drivers and ORMs.
---

# FAQ

## How do I type SQL queries in Python?

Start the query string with `--sql`. `sqlty rewrite .` infers the row type from
the casts in the query or from your `CREATE TABLE` statements, and wraps the
string as `SQL[T]`, for example `SQL[tuple[int, str]]`. `SQL[T]` is a
`str` subclass, so the query still runs anywhere a string does, and mypy,
pyright and ty see the row type. `sqlty check .` reports when the SQL and `T` no
longer agree. See the [Quickstart](quickstart.md).

## When should I use sqlty?

When you write raw SQL as string literals and want the type checker to know what
each query returns and takes. sqlty fits a codebase with a schema dump or
migrations in the repository, where a renamed or retyped column should fail CI,
not production. It also fits code that adopts types one query at a time, scripts
and notebooks, and SQL written by AI assistants. See [Use cases](use-cases.md).

## When should I not use sqlty?

When the SQL is assembled from arbitrary runtime strings, comes from a query
builder, or is a dbt or Jinja template: none of these is read. A query built from
literals in `if`/`else` branches is read with
[query variants](guide/query-variants.md). When you use an ORM's query API, use the ORM's
typing support instead. sqlty checks statically, so if you need rows validated
as they arrive, use Pydantic. See
[When to use something else](motivation.md#when-to-use-something-else).

## How can I write raw SQL in Python without an ORM?

Keep the SQL as a string literal and pass it to your driver: psycopg, PyMySQL,
`sqlite3` or any other. sqlty adds types around the string without changing it,
so the query runs as written, with no query builder or model layer. With
[psycopg](guide/psycopg.md), `execute(conn, SQL[User](...))` returns a
`Cursor[User]` whose rows are `User` objects. See
[Raw SQL without an ORM](use-cases.md#raw-sql-without-an-orm).

## How do I pass values into a SQL query safely?

Use the driver's placeholders, such as `%s`, `%(name)s`, `$1`, `?` or `:name`,
and pass the values as parameters. Never build the query with f-strings, `%` or
`str.format()`: the driver escapes parameters, but not text pasted into the SQL.
sqlty gives each placeholder a type from where it sits in the query, and
`sqlty check` reports a call that passes the wrong number of values or a value
of the wrong type. See [Query parameters](guide/parameters.md).

## How do I get typed rows instead of tuples of `Any`?

Annotate the query with a row type: a `TypedDict`, `NamedTuple`, dataclass or
Pydantic model, as `SQL[User](...)`. `sqlty check` compares its fields with the
columns the query returns, by count, name and type. With psycopg,
`sqlty.drivers.psycopg.execute` picks the matching row factory, so each row is
built as `User` at runtime. See [Row types](guide/row-types.md).

## Does sqlty need a database connection?

No. sqlty reads column types from casts in the query or from `CREATE TABLE`
statements in a schema file, such as a `pg_dump --schema-only` dump or a
migrations snapshot. It runs offline, in an editor, pre-commit or CI. See
[Schema inference](guide/schema-inference.md).

## How do I keep raw SQL queries in sync with schema.sql and mypy or Pyright?

Point `schema` under `[tool.sqlty]` at your `schema.sql`, a migrations
directory or both. `sqlty rewrite .` writes each query's row type into the source
as `SQL[T]`, which mypy, Pyright and ty then check at every use of the rows.
`sqlty check .` fails when a query names a table or column the schema lacks, or
when `T` no longer matches what the query returns, and `--fix` updates stale
annotations. Run both in pre-commit and CI, as
[CI and pre-commit](recipes/ci.md) shows.

## How do I check in GitHub Actions whether a migration breaks existing queries?

Run `sqlty breaking --against origin/${{ github.base_ref }}` in the pull
request's workflow, with `fetch-depth: 0` on checkout. It checks the base
branch's queries against the new schema, and the new queries against the old
schema, the two mixes a rolling deploy runs, and fails on a dropped column or a
column made nullable that either side still reads. `--output-format github`
annotates the lines in the diff. See [GitHub Actions](recipes/ci.md#github-actions)
and [Breaking schema changes](guide/breaking-changes.md).

## Can sqlty catch totals that a join counts twice?

Yes. `fanout-aggregate` reports a `SUM`, `AVG` or `COUNT` over a table whose
rows a one-to-many join repeats, such as averaging order totals after joining
their items. `chasm-join` reports a table joined one-to-many to two others,
such as orders to items and to payments. sqlty reads the primary, unique and
foreign keys of your schema, so no database is needed. See
[Joins and aggregates](guide/joins.md).

## Can sqlty catch a join on the wrong key?

Yes. `foreign-key-mismatch` reports a foreign key column compared with a
column it does not reference, such as `products.id = orders.customer_id`. Turn
on `entity-mismatch` in `[tool.sqlty.rules]` to also compare primary keys with
each other. It is off by default, because a polymorphic id
or a schema without foreign keys can compare unrelated keys on purpose. See
[Joins on the wrong key](guide/joins.md#joins-on-the-wrong-key).

## Is sqlty a semantic layer?

No. Semantic layers such as MetricFlow, Cube and LookML define metrics and
generate the SQL that computes them, guarding against aggregates over rows a
join repeats. sqlty generates no SQL: it reports those aggregates in the SQL
you write. See [Joins and aggregates](guide/joins.md).

## Which databases and drivers does sqlty support?

PostgreSQL, MySQL and SQLite are fully supported, with types following psycopg
3, PyMySQL and `sqlite3`. Other dialects that sqlparser-rs reads, such as
DuckDB, BigQuery, Snowflake and ClickHouse, work on a best-effort basis. See
[Drivers and ORMs](guide/drivers-and-orms.md) and the
[Engine](reference/engine.md#dialects).

## Does sqlty work with SQLAlchemy, Django or other ORMs?

Yes, for the raw SQL you run through them, such as SQLAlchemy's `text()` with
`:name` placeholders. sqlty types the value the driver returns, and some ORMs
convert it first, for example SQLite dates to `datetime.date`.
[Drivers and ORMs](guide/drivers-and-orms.md) lists those conversions and what
to annotate, and [Execute raw SQL](guide/execute-raw-sql.md) shows each driver.

## Can I keep queries in `.sql` files?

Yes. Point `queries` in `[tool.sqlty]` at your `.sql` files, and `sqlty check`
runs the same rules on the named queries that aiosql, PugSQL, sqlc and PgTyped read. See
[Queries in .sql files](guide/sql-files.md).

## How do I format SQL query strings in Python?

Write the query as a triple-quoted string and run `sqlty format .`. It lays out
the SQL with sqruff's layout rules, in your project's dialect, and changes only
whitespace, so the query means the same. `sqlty format --check .` fails CI when
a query is not formatted. See [Formatting queries](guide/formatting.md).

## Is sqlty a query builder or an ORM?

No. You write the SQL yourself, and sqlty checks it. It infers types, rewrites
the annotations in your source and lints the queries, but it never generates
SQL or maps tables to classes. See [Why SQLTy?](motivation.md).

## How does sqlty compare with asyncpg_typed?

asyncpg_typed checks types you declare by hand when asyncpg prepares each query
on a live PostgreSQL server. sqlty infers the types from casts or a schema and
checks them statically, with no database, for PostgreSQL, MySQL, SQLite and
DuckDB, and it also infers nullability. asyncpg_typed types the rows of asyncpg's
own methods (sqlty through its `sqlty.drivers.asyncpg` helpers) and compares `StrEnum`
fields of any row type with the database, which sqlty does for parameters and Pydantic
fields.
See [asyncpg_typed](vs-asyncpg-typed.md).

## Which Python versions are supported?

The `sqlty` package, with `SQL[T]` and the psycopg helpers, runs on Python 3.14 and
3.15. The native executable needs no Python and runs `sqlty check` on code for any
Python 3 version, while `SQL[T]` annotations need the package: `brew install jirikuncar/sqlty/sqlty` or `npx @sqlty/cli check`. See
[Installation](installation/index.md).

## Is sqlty a SQL linter?

Yes. Besides types, `sqlty check` has [over 80 rules](linting.md) for database apps: `select-star`,
`unknown-column`, `ambiguous-column`, `duplicate-alias`, `unused-cte`, joins that count
totals twice, parameter mismatches and migration safety among them. The
[`sqruff`](reference/rules/sqruff.md) rule adds sqruff's style rules, and
`sqlty format` lays queries out.

## Does sqlty read SQL outside Python strings?

Yes: named queries in [`.sql` files](guide/sql-files.md), TypeScript and JavaScript
`sql` templates through the [ESLint plugin](recipes/eslint.md), and migrations with
[`sqlty breaking`](guide/breaking-changes.md). dbt and Jinja templates are not read.

## Is there training for sqlty?

Yes. Team training covers adopting sqlty in an existing codebase, from the first
`sqlty rewrite` to typed queries checked in CI. Write to
[sqlty@kuncar.dev](mailto:sqlty@kuncar.dev?subject=SQLTy%20training).
