---
description: "Reference for every SQLTy configuration key in sqlty.toml, pyproject.toml or Cargo.toml: schema, dialect, queries, rules and file selection."
---

# Configuration

SQLTy reads `sqlty.toml`, `[tool.sqlty]` from `pyproject.toml`, or `[package.metadata.sqlty]`
or `[workspace.metadata.sqlty]` from `Cargo.toml`. The CLI uses, for each file, the nearest
of them above it, unless
[`--config-file` or `--isolated`](cli.md#configuration-flags) picks one file or none; the magic codec
searches from the current directory. Command-line flags override the file. An unknown key, rule or
severity is an error (exit 2) that names the file and suggests the closest match.

In every case a `pyproject.toml` without `[tool.sqlty]`, or a `Cargo.toml` without
either Cargo table, is skipped, so a package's packaging-only file in a monorepo
does not hide the root config. The closest file wins; settings are not merged with files in
parent directories, unless it names one with [`extend`](#extend). Command-line flags (`--dialect`,
`--schema`, `--untyped`, `--exclude`, `--extend-exclude`, `--error`/`--warn`/`--ignore`)
and `-c KEY=VALUE` assignments override the file for every path.

```toml
[tool.sqlty]
dialect = "postgres"
schema = "schema.sql"
import-style = "from sqlty import SQL"
untyped = "skip"

[tool.sqlty.rules]
select-star = "ignore"
stale-type = "error"

[[tool.sqlty.functions]]
import-path = "db.sql"
query-param = "query"
```

## `sqlty.toml`

`sqlty.toml` holds the same keys at the top level, without the `tool.sqlty` prefix.

`sqlty.toml`:

```toml
dialect = "postgres"
schema = "schema.sql"

[rules]
select-star = "ignore"

[[functions]]
import-path = "db.sql"
query-param = "query"
```

A project without a `pyproject.toml` needs no Python packaging file to hold
its settings. In a directory with both, `sqlty.toml` wins and `pyproject.toml` is
not read, as in ruff. Relative paths start from the directory of the file
that holds them, whichever it is.

## `Cargo.toml`

A Rust crate keeps the same keys under `[package.metadata.sqlty]`, where Cargo
allows tool settings and ignores them.

`Cargo.toml`:

```toml
[package]
name = "app"
version = "0.1.0"

[package.metadata.sqlty]
dialect = "postgres"
schema = "schema.sql"

[package.metadata.sqlty.rules]
select-star = "ignore"
```

A Cargo workspace keeps them under `[workspace.metadata.sqlty]` of its root
`Cargo.toml`. A member crate without its own `[package.metadata.sqlty]` uses the
workspace table, since the upward search skips the member's `Cargo.toml` and reaches
the root. A root `Cargo.toml` with both tables reads `[package.metadata.sqlty]`.

`Cargo.toml`:

```toml
[workspace]
members = ["app", "worker"]

[workspace.metadata.sqlty]
dialect = "postgres"
schema = "db/schema.sql"
```

A directory with more than one file reads the first of `sqlty.toml`,
`pyproject.toml` and `Cargo.toml` that holds a SQLTy table, and no other.

<!-- generated:config-keys -->
| Key | Type | Default | Used by | Summary |
|-----|------|---------|---------|---------|
| [`dialect`](#dialect) | `"postgres"`, `"sqlite"`, `"mysql"`, ... | `"postgres"` | `rewrite`, `check` | SQL dialect of queries and schema |
| [`version`](#version) | version specifier, such as `">=16"` | any version | `check` | Server versions the database runs on: syntax and functions the oldest lacks are reported, and rules and documentation links follow the oldest |
| [`driver`](#driver) | `"asyncpg"`, `"psycopg"`, `"pymysql"`, `"sqlite3"` | none | `rewrite`, `check` | Driver whose own loaders type PostgreSQL values: ranges, and with asyncpg JSON, bit strings and geometric types |
| [`python`](#python) | path | discovered | `rewrite`, `check` | Python environment configured helpers are imported from: an interpreter, a virtual environment or a `sys.prefix` directory, relative to this file |
| [`python-version`](#python-version) | `"3.12"` to `"3.15"` | lower bound of `requires-python`, else the environment's | `rewrite`, `check` | Python version the sources are read as: its standard library, and closed `TypedDict`s from 3.15 |
| [`schema`](#schema) | string or list of strings | none | `rewrite`, `check` | Schema `.sql` files, directories or globs, relative to the configuration file |
| [`migrations`](#migrations) | string or list of strings | none | `rewrite`, `check`, `breaking` | Migration `.sql` files, directories or globs, in the order they run, that the migration rules judge; they type queries when `schema` is not set |
| [`migration-tool`](#migration-tool) | `"sqlx"`, `"golang-migrate"` | none | `breaking` | The tool that runs the `migrations` files that carry no goose or dbmate marker; without it each statement is judged as committing on its own |
| [`queries`](#queries) | string or list of strings | none | `check` | `.sql` files of named queries (aiosql, sqlc, PugSQL, PgTyped), directories or globs, relative to the configuration file |
| [`query-format`](#query-format) | `"auto"`, `"aiosql"`, `"sqlc"`, `"pugsql"`, `"pgtyped"`, `"file"` | `"auto"` | `check` | How `queries` files name their queries; `auto` reads each file's first header |
| [`rules`](#rules) | table of rule = severity or options | per-rule defaults | `check` | Severity per lint rule: `"error"`, `"warn"` or `"ignore"`, or a table with `severity` and the rule's options |
| [`overrides`](#overrides) | array of tables | `[]` | `check` | Rule severities for the files `include` matches and `exclude` does not, on top of `rules` |
| [`import-style`](#import-style) | string | `"from sqlty import SQL"` | `rewrite`, `strip`, `check`, magic codec | How rewritten code imports and spells the wrapper |
| [`untyped`](#untyped) | `"skip"`, `"sentinel"` | `"skip"` | `rewrite` | Whether queries of unknown row type are wrapped as `SQL[UNTYPED]` |
| [`json-types`](#json-types) | `"typing.Any"`, `"typing.TypedDict"`, `"sqlty.JSON"` | `"typing.Any"` | `rewrite`, `check --fix` | How a JSON column is typed: `typing.Any`, a generated `TypedDict` where its shape is known, and `sqlty.JSON` where it is not |
| [`param-types`](#param-types) | `true`, `false` | `true` | `rewrite`, `check --fix` | Whether `SQL[R]` calls get the type of their parameters, `SQL[R, P]` |
| [`row-style`](#row-style) | `"tuple"`, `"namedtuple"`, `"typeddict"`, `"dataclass"`, `"pydantic"` | `"tuple"` | `rewrite`, `check --fix` | What a query run only by `sqlty.drivers` helpers, and a composite column, get as their type: `tuple`, or a generated class |
| [`preview`](#preview) | boolean | `true` | `check` | Check queries built in branches once per variant; `false` skips them |
| [`max-query-variants`](#max-query-variants) | positive integer | `64` | `check` | The most variants of a query built in branches that `check` checks |
| [`coerce-row-types`](#coerce-row-types) | list of strings | `[]` | `check` | `TypedDict`, `NamedTuple` and dataclass rows, as `module.Name`, the code validates with Pydantic |
| [`functions`](#functions) | array of tables | `[]` | `check` | Helper functions whose string argument is a query |
| [`types`](#types) | table of SQL type or `table.column` = Python type | `{}` | `rewrite`, `check` | Python types a converter above the driver gives a SQL type or a column |
| [`deprecated-columns`](#deprecated-columns) | table of `table.column` = `{ use, remove-after }` | `{}` | `check` | Columns scheduled for removal: `deprecated-column` reports every read |
| [`tenancy`](#tenancy) | table of `table`, `exclude`, `columns`, `session-functions` | none | `check` | The tenant table: `tenant-scope` reports queries that do not filter by its key |
| [`format-command`](#format-command) | list of strings | none | `rewrite`, `check --fix` | Formatter run on each file `rewrite` or `check --fix` changes, with the path appended |
| [`extend`](#extend) | string | none | `rewrite`, `strip`, `check`, magic codec | Another configuration file this one is applied on top of, relative to this file |
| [`databases`](#databases) | table of tables | `{}` | `rewrite`, `check` | Named databases, each with its own `dialect`, `schema`, `migrations` and the files it applies to |
| [`baseline`](#baseline) | path | none | `check` | Baseline file of accepted diagnostics, relative to this file: `check` reports only the others, `check --update-baseline` writes it |
| [`exclude`](#exclude-and-extend-exclude) | list of globs | see [Default excludes](#exclude-and-extend-exclude) | `rewrite`, `strip`, `check` | Globs skipped while walking a directory; replaces the default list |
| [`extend-exclude`](#exclude-and-extend-exclude) | list of globs | `[]` | `rewrite`, `strip`, `check` | Globs skipped in addition to `exclude` or the defaults |
| [`respect-gitignore`](#respect-gitignore) | boolean | `true` | `rewrite`, `strip`, `check` | Skip the files `.gitignore` ignores while walking a directory |
<!-- /generated:config-keys -->

## `dialect`

SQL dialect for queries and the schema: `"postgres"` (default), `"sqlite"`,
`"mysql"`, `"mariadb"`, `"cockroachdb"`, or another [dialect](engine.md#dialects) sqlparser-rs knows. CLI:
`--dialect`, which overrides this key. See
[Dialects](../guide/schema-inference.md#dialects).

## `version`

The server versions the database runs on, as a specifier: `">=16"`, or `">=14,<18"` for an
app that supports several releases. Clauses use `>=`, `>`, `<=`, `<`, `==` or `!=` and are
joined by commas. Syntax the oldest allowed version lacks is
[`unsupported-syntax`](rules/unsupported-syntax.md), and a built-in function it lacks is
[`unknown-function`](rules/unknown-function.md), each naming the version that adds it. A
built-in function a later allowed version removed is `unknown-function` too, naming the
version that removed it. Without a lower bound any version is allowed, so only removed
functions are reported; without `version` nothing is. With `dialect = "mariadb"` or
`"cockroachdb"`, `version` is a configuration error: their function catalogs name no release.

```toml
[tool.sqlty]
version = ">=16"
```

Each [database](#databases) can set its own; one without `version` inherits this one unless
it sets another `dialect`. `>16` still allows 16.x minor releases: write `>=17` for 17. So far
PostgreSQL and SQLite are checked:

- PostgreSQL: the syntax `MERGE` (15), `MERGE ... RETURNING`, `WHEN NOT MATCHED BY SOURCE`
  and `JSON_TABLE` (17), `RETURNING old`/`new` (18), `IGNORE NULLS`/`RESPECT NULLS` and
  `ON CONFLICT DO SELECT` (19), the functions added in 15 to 19, such as `regexp_count` (15),
  `uuidv7` (18) and `error_on_null` (19), and the exclusive backup functions 15 removed, such
  as `pg_start_backup`.
- SQLite: the syntax `UPDATE ... FROM` (3.33), `RETURNING` (3.35), the `->` and `->>`
  operators (3.38), and `RIGHT` and `FULL` joins and `IS [NOT] DISTINCT FROM` (3.39), and the
  core functions added since 3.31, such as `iif` (3.32), the math functions (3.35) and
  `unixepoch` (3.38).

Every database's [inference rules](engine.md#inference-rules) hold for the server versions
they name: a rule that does not hold for the oldest allowed version types nothing, and the
documentation links of `check --explain`, hover and signature help name the oldest allowed
version's manual, or the newest one the vendor publishes.

`sqlty check`, the language server, the ESLint plugin (which also takes a `version` option),
`sqlty-vet` and the WebAssembly engine report them.
`sqlty.core.load_schema` takes it as `version`.
[#1848](https://github.com/jirikuncar/sqlty/issues/1848) tracks DuckDB and `sqlty breaking`.

## `driver`

The driver your code reads rows with, when it loads PostgreSQL values as its own classes
or other than the default mapping does. `"psycopg"` types ranges and multiranges as
psycopg loads them:

| SQL | Python |
|-----|--------|
| `int4range`, `int8range` | `psycopg.types.range.Range[int]` |
| `numrange` | `psycopg.types.range.Range[decimal.Decimal]` |
| `daterange` | `psycopg.types.range.Range[datetime.date]` |
| `tsrange`, `tstzrange` | `psycopg.types.range.Range[datetime.datetime]` |
| `int4multirange`, ... | `psycopg.types.multirange.Multirange[...]` of the same type |

```toml
[tool.sqlty]
driver = "psycopg"
```

`"asyncpg"` types them as [asyncpg](https://magicstack.github.io/asyncpg/current/usage.html#type-conversion)
loads them, and its other codecs too:

| SQL | Python |
|-----|--------|
| `json`, `jsonb` | `str`, columns and expressions alike (`doc -> 'a'`, `jsonb_build_object(...)`) |
| `bit`, `varbit` | `asyncpg.BitString` |
| `point`, `line`, `lseg`, `box`, `path`, `polygon`, `circle` | `asyncpg.Point`, `asyncpg.Line`, `asyncpg.LineSegment`, `asyncpg.Box`, `asyncpg.Path`, `asyncpg.Polygon`, `asyncpg.Circle` |
| `int4range`, ... | `asyncpg.Range[int]`, ... |
| `int4multirange`, ... | `list[asyncpg.Range[int]]`, ... |

asyncpg also loads `"char"` as `bytes`, which SQLTy cannot tell from `char(n)`: annotate it.

The entries sit under [`types`](#types), which can replace any of them. Without
`driver`, every type the mapping names is from the standard library, so a project
that does not use a driver's classes never gets its import from `rewrite`. Other dialects
ignore it.

## `python`

The Python environment SQLTy reads: the modules of
[`functions`](#functions) are found in its `site-packages`, and its interpreter gives
the [Python version](#python-version) unless one is set. It is an interpreter
(`".venv/bin/python3"`), a virtual environment (`".venv"`) or a `sys.prefix` directory
(`"/usr"`), relative to this file. CLI: `--python PATH` (or `--venv`), relative to the
current directory, which overrides this key.

Without either, the `sqlty` executable looks for `VIRTUAL_ENV`, a Conda environment, the
nearest `.venv`, then `python3` on `PATH`, and the Python package uses the interpreter
it runs in. Set it when a repository has several environments or a CI image keeps its
environment elsewhere:

```toml
[tool.sqlty]
python = "services/api/.venv"
```

A path that is not an environment is an error, and so are paths whose configurations
name different environments: check them separately or pass `--python`. SQLTy runs the
interpreter `--python` names when it needs its version, never one this key names, since
the key may come from the code being checked; it reads the version from `pyvenv.cfg` or
the `site-packages` path instead. `sqlty breaking` and `sqlty server` take `--python`
only. `sqlty check --show-settings` prints the interpreter and what chose it.

## `python-version`

The Python version SQLTy reads your sources as, one of `"3.12"` to `"3.15"`. It decides
which standard-library modules exist (`annotationlib` from 3.14) and whether generated
parameter `TypedDict`s are closed (3.15). CLI: `--python-version`, which overrides this
key. Without either, SQLTy takes the lower bound of `requires-python` in the nearest
`pyproject.toml` that has one, then the version of the Python environment, so a project
is checked for the oldest Python it supports:

```toml
[tool.sqlty]
python-version = "3.12"
```

`sqlty check --show-settings` prints the version and where it comes from.

## `schema`

A `.sql` file with `CREATE TABLE` statements, or a list of them, relative to
the directory of the configuration file. Each entry is a file, a directory (every
`*.sql` below it) or a glob (`tables/*.sql`, `**/*.sql`). The files are joined
in the order of the list; directory and glob matches are sorted by path, and a
file named twice is read once. CLI: `--schema`, repeatable (relative to the
current directory). See [Schema inference](../guide/schema-inference.md).

```toml
[tool.sqlty]
schema = ["extensions.sql", "tables/"]
```

## `migrations`

The migrations `sqlty breaking` judges, in the order they run: files, directories and
globs, as in `schema`, in natural order (`V2__` before `V10__`). `schema` is the current
state and never judged; it gives the types, and without it the migrations replayed in
order give them. The two are not compared. Unset, no migration is judged. See
[Migrations that lock tables](../guide/breaking-changes.md#migrations-that-lock-tables).

```toml
[tool.sqlty]
schema = "db/schema"
migrations = "db/migrations"
```

## `migration-tool`

How the files of `migrations` that carry no goose or dbmate marker run: `"sqlx"` or
`"golang-migrate"`. goose and dbmate files need no key. Unset, each statement is judged as
committing on its own. See
[Migrations a tool runs in a transaction](../guide/breaking-changes.md#migrations-a-tool-runs-in-a-transaction).

```toml
[tool.sqlty]
migrations = "migrations"
migration-tool = "sqlx"
```

## `queries`

`.sql` files of named queries that `sqlty check` reads, relative to the directory
of the configuration file: files, directories (every `*.sql` below them) and
globs, as in `schema`. Kept apart from `schema`, so a migration is never read as
a query. See [Queries in `.sql` files](../guide/sql-files.md).

```toml
[tool.sqlty]
schema = "migrations/"
queries = ["sql/**/*.sql"]
```

## `query-format`

How the `queries` files name their queries: `"aiosql"` (`-- name: get-user^`),
`"sqlc"` (`-- name: GetUser :one`), `"pugsql"` (`-- :name get_user :one`),
`"pgtyped"` (`/* @name GetUser */`) or `"file"` (no header: one query per file). `"auto"`, the default, reads each
file's first header, and picks `"file"` when it has none.

## `rules`

Severity per [lint rule](rules.md): `"error"`, `"warn"` or `"ignore"`.
An unknown rule name or severity is an error.

```toml
[tool.sqlty.rules]
select-star = "ignore"
column-name-mismatch = "error"
```

`schema-style` sets every rule of the [schema style](../migration-safety.md#house-style)
group, and `security` every rule of the [security](../migration-safety.md#security) group;
a rule's own key wins over them.

A rule with options takes a table, its severity in `severity`:

```toml
[tool.sqlty.rules.missing-lock-timeout]
severity = "error"
max = "2s"
```

| Rule | Option | Value |
|------|--------|-------|
| [`missing-lock-timeout`](rules/missing-lock-timeout.md#max) | `max` | The longest `lock_timeout` that counts as set, such as `"2s"` |

## `overrides`

Rule severities for some paths only, such as tests or migrations:

```toml
[tool.sqlty.rules]
select-star = "error"

[[tool.sqlty.overrides]]
include = ["tests/**", "conftest.py"]

[tool.sqlty.overrides.rules]
select-star = "ignore"
```

The table follows ty's
[`[[tool.ty.overrides]]`](https://docs.astral.sh/ty/reference/configuration/#overrides):
`include` and `exclude` are lists of globs, and `rules` takes the same
severities as [`rules`](#rules). An entry applies to the files `include`
matches (every file when it is left out) and `exclude` does not:

```toml
[[tool.sqlty.overrides]]
include = ["generated/**"]
exclude = ["generated/important.py"]

[tool.sqlty.overrides.rules]
select-star = "ignore"
```

Globs are relative to the directory of the configuration file and match like
[`exclude`](#exclude-and-extend-exclude): a glob without a slash matches a file
or directory name at any depth, and a matching directory covers every file in
it. Every entry that matches a file is merged over `rules`, later entries
winning. `--error`, `--warn`, `--ignore` and `-c rules.X=...` still win over
both.

An override changes severities only; `dialect`, `schema` and the other keys
apply to the whole project. `check` and `check --fix` read it, and `sqlty breaking`
matches the migration files with it too.

## `import-style`

How rewritten code imports and spells the wrapper. Default:
`"from sqlty import SQL"`.

| Value | Wrapper |
|-------|---------|
| `"from sqlty import SQL"` | `SQL[T](...)` |
| `"from sqlty import SQL as Q"` (any alias) | `Q[T](...)` |
| `"import sqlty"` | `sqlty.SQL[T](...)` |
| `"import sqlty as sy"` (any alias) | `sy.SQL[T](...)` |

`strip` and `check` use the same setting to recognize wrappers, so change it
only on stripped sources. With `untyped = "sentinel"`, `UNTYPED` follows the
style: `from sqlty import UNTYPED`, or `sqlty.UNTYPED` (`sy.UNTYPED`) for
module imports.
Example: [`examples/05_import_style/`](https://github.com/jirikuncar/sqlty/tree/main/examples/05_import_style).

## `preview`

`true` (default) checks [query variants](../guide/query-variants.md): a query built from
names bound in branches is checked once per path that builds it. `false` skips such a
query as `dynamic-query`.

```toml
[tool.sqlty]
preview = false
```

## `max-query-variants`

The most variants of one query that `check` checks, `64` by default. A
query with more is reported as `dynamic-query`, or `unchecked-query` for a
`psycopg.sql` composition, with the count: it is never checked on part of its variants.
Reading stops past 4096 combinations of the parts of a query, or past this setting if it is
higher, even when many of them give the same text. The message then
names that limit: `over 4096 variants`.

```toml
[tool.sqlty]
max-query-variants = 256
```

## `untyped`

`"skip"` (default) leaves row-returning queries of unknown type as plain
strings. `"sentinel"` wraps them as `SQL[UNTYPED](...)`. CLI:
`sqlty rewrite --untyped`. See [Untyped queries](../guide/untyped.md).

## `json-types`

`"typing.Any"` (default) types a JSON column `typing.Any`. `"typing.TypedDict"` makes
`rewrite` and `check --fix` type a JSON column whose shape the query spells out
with generated `TypedDict`s, written after the imports under a
`# sqlty: generated` line. `strip` removes them. `"sqlty.JSON"` does the same and
also types PostgreSQL JSON of unknown shape [`sqlty.JSON`](python-api.md#json). See
[Generated TypedDicts](../guide/json-shapes.md#generated-typeddicts).

```toml
[tool.sqlty]
json-types = "typing.TypedDict"
```

## `param-types`

`true` (default) makes `rewrite` and `check --fix` write the type of the
parameters of a query, `SQL[R, P]`: a `tuple`, or a generated `TypedDict`
for named parameters, written as `json-types` writes its classes.
`strip` removes them. `false` leaves them untyped, `SQL[R]`. See
[Typed parameters](../guide/parameters.md#typed-parameters).

```toml
[tool.sqlty]
param-types = false
```

Example: [`examples/06_param_types/`](https://github.com/jirikuncar/sqlty/tree/main/examples/06_param_types).

!!! warning "Type checkers become stricter than the driver"
    A type checker then rejects calls that psycopg runs: a list for a `tuple`,
    text for another type, a `dict[str, Any]` or extra keys for a `TypedDict`.
    Set `param-types = false` to keep `SQL[R]`.

## `row-style`

`"tuple"` (default) makes `rewrite` and `check --fix` write `SQL[tuple[...]]`. The other
values write a generated class instead, named after the query's target (`GET_USER` gets
`GetUserRow`): a `typing.NamedTuple`, a `typing.TypedDict`, a `@dataclasses.dataclass` or a
`pydantic.BaseModel`. It is written as `json-types` writes its classes, and `strip` removes it.
A PostgreSQL composite column gets a class of the same form named after its type, whichever
way the query is run ([Composite columns](../guide/row-types.md#composite-columns)).
See [Generated row classes](../guide/row-types.md#generated-row-classes).

```toml
[tool.sqlty]
row-style = "namedtuple"
```

!!! warning "Rows change at runtime"
    Only `"namedtuple"` rows can still be indexed and unpacked as tuples.

## `coerce-row-types`

The `TypedDict`, `NamedTuple` and dataclass rows your code validates with Pydantic,
such as through a `TypeAdapter`, each named `module.Name`. `check` reads their fields
as it reads those of a `BaseModel`: in lax mode, and with Pydantic's types taking the
input they validate.

```toml
[tool.sqlty]
coerce-row-types = ["app.rows.User", "app.rows.Order"]
```

A row read straight from the driver gets what the driver returns, so the other rows stay
strict. See [Rows validated with Pydantic](../guide/row-types.md#rows-validated-with-pydantic).

## `functions`

An array of tables registering helper functions. `sqlty check` checks their
calls like those of an [annotated helper](../guide/helpers.md#helpers-you-cannot-annotate)
without editing the signature (a method is `"pkg.db.Db.fetch_all"`):

```toml
[[tool.sqlty.functions]]
import-path = "db.fetch_all"
query-param = "query"
```

<!-- generated:config-function-keys -->
| Key | Required | Description |
|-----|----------|-------------|
| `import-path` | yes | Module path and function name, for example `"app.db.sql"`; a method is `"pkg.db.Db.fetch_all"`. A package that re-exports it, `pkg.Db.fetch_all`, works too. Use `"__main__.sql"` or the file name for a script run directly |
| `query-param` | yes | Name of the parameter that holds the query |
| `return-type-param` | no | Parameter whose argument, such as `return_tp=int`, is the row type of that call instead of an inferred one; `check` compares it with the query columns |
<!-- /generated:config-function-keys -->

Entries without `import-path` or `query-param` are skipped with a warning.

For Go, `import-path` is the package path and the function name, or a method's type and
name; `sqlty-vet` checks each call's string argument as it checks a `db.Query` call:

`sqlty.toml`:

```toml
[[functions]]
import-path = "example.com/app/db.Store.Run"
query-param = "query"
```

## `types`

The Python type a converter above the driver gives a SQL type or a column. SQLTy
types the value the [reference driver](types.md) returns; when your code reads
values through something that converts them (an ORM, `sqlite3` with
`detect_types`), say what it returns:

```toml
[tool.sqlty.types]
DATE = "datetime.date"
TIMESTAMP = "datetime.datetime"
BOOLEAN = "bool"
"events.duration" = "datetime.timedelta"
```

A key with a dot is `table.column`; any other is a SQL type name, read in the
project's dialect (`NUMERIC` covers `DECIMAL(10, 2)`). The type applies to
every value of that SQL type a query returns: a column, a cast or an expression
(`MAX(day)`, `doc -> 'a'`). An array takes `ARRAY`'s, or is a list of its elements'
(`array_agg(price)`), and a column named by `table.column` keeps its own. See
[Drivers and ORMs](../guide/drivers-and-orms.md#what-to-annotate).

A `table.column` entry also types the columns whose foreign keys reference that column, unless
they have an entry of their own. One entry with a `NewType` gives an id to its table and to
every foreign key to it:

```toml
[tool.sqlty.types]
"customers.id" = "app.ids.CustomerId"
```

`SELECT customer_id FROM orders` is then `SQL[tuple[app.ids.CustomerId]]`, and `CustomerId` is
reported on any other column, such as `products.id`.

It works from the other end too: `"orders.customer_id" = "app.ids.CustomerId"` also types
`customers.id` and every other foreign key to it, unless an entry already reaches them. Where
two entries reach the same column, the first in the file wins, and an entry of a database or of a
file that extends another comes before those it adds to. A column that is alone its
table's primary key keeps its type to itself: `"employees.id"` does not type the `persons.id` it
references. Without a foreign key, give each column an entry; several can name one type.

`ARRAY = "list"` types every array column as a list of its element's type, with
the element's own override: in SQLite, where an ORM decodes the JSON text it
stores, `INT[]` and `ARRAY_DATE` become `list[int]` and `list[datetime.date]`
with `DATE = "datetime.date"`.

For Go, the value is a Go type: an import path and a name such as
`"github.com/google/uuid.UUID"`, or a built-in type such as `"int64"`; see
[Go](../recipes/go.md#configure-the-schema). Python and Go read the same table, so a project
with both keeps a configuration file for each.

`rewrite` and `check --fix` import the module a type names (`import app.models` for
`app.models.Status`), as they import `datetime`. `strip` leaves that import, since
it reads no configuration.

## `deprecated-columns`

Columns scheduled for removal, keyed by `table.column`. The
[`deprecated-column`](rules/deprecated-column.md) rule reports every query that
reads one; writing it stays allowed until the migration that drops it.

```toml
[tool.sqlty.deprecated-columns]
"users.legacy_email" = { use = "email", remove-after = "2027-02-20" }
"orders.note" = {}
```

| Key | Value |
|-----|-------|
| `use` | The column to read instead, shown in the message |
| `remove-after` | The date the column goes, shown in the message |

Both are optional. A schema in the key is dropped, as in [`types`](#types).

## `tenancy`

The tenant table of a multi-tenant schema. The
[`tenant-scope`](rules/tenant-scope.md) rule reports every query that reads, updates
or deletes rows of a tenant table without filtering by its tenant key.

```toml
[tool.sqlty.tenancy]
table = "orgs"
exclude = ["audit_log.org_id"]
columns = ["events.org"]
session-functions = ["auth.uid"]
```

| Key | Value |
|-----|-------|
| `table` | The tenant table |
| `exclude` | `table.column` keys of data shared across tenants |
| `columns` | `table.column` tenant ids without a foreign key to `table` |
| `session-functions` | Functions a PostgreSQL row-level security policy reads the session's tenant from |

The tenant keys are the primary key of `table` and each foreign key to it, less
those with a column in `exclude`, plus each column of `columns` and each column a
PostgreSQL policy compares to a session value (see
[Row-level security](rules/tenant-scope.md#row-level-security)). `table` is looked
up as a query names it; a schema in an `exclude` or `columns` key is dropped, as in
[`types`](#types).

[`tenant-policy`](rules/tenant-policy.md) reports, on the schema files, a tenant
table whose row-level security does not scope every role and command to one tenant.

## `format-command`

A formatter `rewrite` and `check --fix` run on each file they change, with the
file's path appended to the command. A long `SQL[tuple[...]]` wrapper then
leaves the file formatted, instead of failing your formatter's check until it
runs again.

```toml
[tool.sqlty]
format-command = ["ruff", "format", "--quiet"]
```

Files that are not changed are never formatted, and `--check` and `--diff`
write nothing, so they run no formatter. A formatter that fails is reported as
a warning and the file keeps SQLTy's changes. `rewrite` stays idempotent with a
formatter: a wrapper the formatter split over several lines is recognized as
already written.

`rewrite` adds its imports (`from sqlty import SQL`, `import datetime`) at the top of
the import block, below the module docstring, without sorting them into your groups.
To keep an import sorter's check passing, sort them as part of the command, for example
with a script:

```bash
#!/bin/sh
# scripts/format.sh: sort imports, then format
ruff check --select I --fix --quiet "$@" && ruff format --quiet "$@"
```

```toml
[tool.sqlty]
format-command = ["sh", "scripts/format.sh"]
```

## `extend`

A package in a monorepo keeps its own configuration and shares the rest with the root.

`packages/billing/pyproject.toml`:

```toml
[tool.sqlty]
extend = "../../pyproject.toml"
schema = "db/billing.sql"

[tool.sqlty.rules]
select-star = "error"
```

The package's settings are applied on top of the extended file's:

- `rules`, `types` and `deprecated-columns` merge key by key, so the package adds or changes single entries.
- Any other key the package sets replaces the extended one, `functions` and `overrides` included.
- `schema` and `queries` of the extended file keep pointing at the files it names.
- `exclude`, `extend-exclude` and `overrides` globs match paths relative to the package's file.

`extend` is relative to the file that holds it, and the extended file may extend another.
It reads `sqlty.toml`, `pyproject.toml` or `Cargo.toml` as the upward search does. A
missing file, or a chain that comes back to a file already in it, is an error.

!!! note "The editor reloads on its own files only"
    `sqlty server` reloads when a `sqlty.toml`, `pyproject.toml` or `Cargo.toml` changes.
    An extended file of another name takes effect when the server restarts.

## `databases`

One package can query several databases, each with its own dialect and schema. Name each
one under `databases`; the top-level keys stay the default database.

```toml
[tool.sqlty]
schema = "db/app.sql"

[tool.sqlty.databases.analytics]
dialect = "sqlite"
schema = "db/analytics.sql"
queries = ["sql/analytics"]
include = ["src/app/reports"]
exclude = ["legacy.py"]

[tool.sqlty.databases.analytics.rules]
select-star = "ignore"
```

A file is checked against the first database that names it:

1. A `.sql` file its `queries` names.
2. A file its `include` globs match and its `exclude` globs don't, matched as
   [`overrides`](#overrides) match.
3. Any other file uses the default database.

A database takes `dialect`, `version`, `schema`, `migrations`, `migration-tool`, `queries`, `query-format`,
`rules`, `types`, `deprecated-columns` and `functions`. A key it leaves unset is the
top-level one, except `schema` and `migrations`, taken as a pair: a database that sets
either takes neither from the top level, and one that sets neither types its queries like
the top level but judges no migration; `rules`,
`types` and `deprecated-columns` merge key by key, so a database changes single entries. Every other setting, such as `import-style`,
applies to all databases. Its paths and globs are relative to the configuration file.

`--dialect` and `--schema` apply to the default database and to a database that names
neither; `--migrations` applies to every database. A database name is letters, digits, `-` and `_`; `default` is reserved.

!!! note "The magic codec reads the default database"
    `# coding: sqlty` decodes a module with the top-level settings, whatever database its
    path belongs to. [#985](https://github.com/jirikuncar/sqlty/issues/985) tracks naming
    the database in the declaration.

### Name the database in the query

A query string names its database on the marker line, and a `.sql` file in a header
line above its first query. The name overrides the file's database for that query.

```toml
[tool.sqlty]
schema = "app.sql"

[tool.sqlty.databases.analytics]
dialect = "sqlite"
schema = "analytics.sql"
```

`app.sql`:

```sql
CREATE TABLE users (id TEXT NOT NULL);
```

`analytics.sql`:

```sql
CREATE TABLE events (n INTEGER NOT NULL);
```

```python
users = "--sql\nSELECT id FROM users"
events = "--sql sqlty:db=analytics\nSELECT n FROM events"
# rewritten: users = SQL[tuple[str]]("--sql\nSELECT id FROM users")
# rewritten: events = SQL[tuple[int]]("--sql sqlty:db=analytics\nSELECT n FROM events")
```

```sql
-- sqlty: db=analytics

-- name: count_events
-- error:
SELECT COUNT(*) FROM events;
```

The query is read with that database's `dialect`, `schema` and `types`, and
`db=default` names the top-level one. Its `rules` stay those of the file. Everything
after `--sql` on the marker line is a SQL comment, so the database still runs the query
as written; under MySQL, write `-- sql sqlty:db=analytics`. A name the project does not
configure is [`unknown-database`](rules/unknown-database.md).

### Helpers of a database

A helper a database lists in its `functions` checks its calls against that database, in
any file. You can keep a warehouse client next to the application code, without moving
its callers under the database's `include`.

```toml
[tool.sqlty]
schema = "app.sql"

[tool.sqlty.databases.analytics]
dialect = "sqlite"
schema = "analytics.sql"

[[tool.sqlty.databases.analytics.functions]]
import-path = "app.warehouse.fetch"
query-param = "query"
return-type-param = "form"
```

`app.sql`:

```sql
CREATE TABLE users (id TEXT NOT NULL);
```

`analytics.sql`:

```sql
CREATE TABLE events (n INTEGER NOT NULL);
```

`app/warehouse.py`:

```python
def fetch[T](query: str, form: type[T]) -> list[T]: ...
```

```python
from app.warehouse import fetch

# error: [column-type-mismatch] "tuple[str] item 0 is str but query column 'n' infers int"
fetch("SELECT n FROM events", tuple[str])
```

A query that names its database, `--sql sqlty:db=default` say, keeps it. Completion and
hover in a helper's query still read the file's database.

## `baseline`

A JSON file of the diagnostics the project accepts, relative to this file (not the
schema `sqlty breaking --against` compares with):

```toml
[tool.sqlty]
baseline = "sqlty-baseline.json"
```

`sqlty check` reports only the diagnostics the file does not hold, and
`sqlty check --update-baseline` writes it; `--baseline PATH` overrides it. See
[Adopt SQLTy with a baseline](../recipes/ci.md#adopt-sqlty-with-a-baseline). The editor
shows every diagnostic.

## `exclude` and `extend-exclude`

Directories the CLI walks skip these globs. `exclude` replaces the default
list; `extend-exclude` adds to whichever list applies.

The default excludes are:

<!-- generated:config-default-excludes -->
`.bzr`, `.direnv`, `.eggs`, `.git`, `.git-rewrite`, `.hg`, `.ipynb_checkpoints`, `.mypy_cache`, `.nox`, `.pants.d`, `.pyenv`, `.pytest_cache`, `.pytype`, `.ruff_cache`, `.svn`, `.tox`, `.venv`, `.vscode`, `__pypackages__`, `_build`, `buck-out`, `dist`, `node_modules`, `site-packages`, `venv`
<!-- /generated:config-default-excludes -->

A glob without a slash matches a file or
directory name at any depth; one with a slash matches the path relative to
the configuration file that holds it, and `**` recurses. Files named on the
command line are always processed, unless `--force-exclude` is given. The CLI's `--exclude` and
`--extend-exclude` take the same globs, relative to the current directory.

```toml
[tool.sqlty]
extend-exclude = ["migrations", "gen/*.py"]
```

## `respect-gitignore`

Directories the CLI walks also skip what git ignores: every `.gitignore` from
the repository root down, and `.git/info/exclude`, with negations (`!keep.py`)
and nested files read as git reads them. Build output and generated code are
usually listed there already, so they need no `exclude` entry. Outside a git
repository nothing is skipped this way; the global `core.excludesFile` is not
read.

```toml
[tool.sqlty]
respect-gitignore = false
```

Files named on the command line are always processed. The CLI's
`--respect-gitignore` and `--no-respect-gitignore` override the setting.
