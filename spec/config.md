# Configuration

The keys, their types and defaults are normative as listed in the generated table of
[docs/reference/configuration.md](../docs/reference/configuration.md); the requirements
below say how settings are found and combined.

## Files

r[config.files]
Settings MUST be read from `sqlty.toml` (top-level keys), `[tool.sqlty]` in
`pyproject.toml`, or `[package.metadata.sqlty]` / `[workspace.metadata.sqlty]` in
`Cargo.toml`. A `pyproject.toml` or `Cargo.toml` without a SQLTy table MUST be skipped. In
one directory the first of `sqlty.toml`, `pyproject.toml`, `Cargo.toml` that holds a SQLTy
table wins and no other is read.
Verified by: rust/crates/sqlty-config/tests/config.rs, tests/test_config.py

r[config.nearest]
Each checked file MUST use the nearest configuration above it. Configurations are not
merged with parent directories unless `extend` names one, applied underneath.
Relative paths start from the directory of the file that holds them.
Verified by: rust/crates/sqlty-project/tests/workspace.rs, rust/crates/sqlty-python/tests/api/project.rs

r[config.nearest.modules]
A checked file MUST NOT see the helpers, row types, fragments and driver aliases of a
module of a sibling project: one whose configuration's directory neither holds the file's
configuration nor lies inside its directory. Modules of its own project, of projects
nested in it or holding it, and modules without a configuration stay visible, so a shared
library of a monorepo's root serves its packages, while checking a parent of sibling
projects reports for each file what checking its project's directory does.
Verified by: rust/crates/sqlty-cli/tests/cli/sibling-projects.md, rust/crates/sqlty-project/tests/workspace.rs

r[config.validation]
An unknown key, rule or severity, or a value of the wrong type, MUST be a configuration
error (exit 2) that names the file and suggests the closest match. Validation MUST be the
same in every host.
Verified by: rust/crates/sqlty-config/tests/config.rs, rust/crates/sqlty-wasm/tests/config.rs, tests/test_rule_overrides.py

r[config.flags]
`--config-file PATH` (or `SQLTY_CONFIG_FILE`) MUST replace the per-file lookup for every
path, with its relative paths from the current directory. `--isolated` MUST ignore every
configuration file and cannot be combined with `--config-file`. `-c KEY=VALUE` MUST apply a
TOML assignment on top, merging tables key by key, last value winning. Flags of the same
name (`--dialect`, `--schema`, `--exclude`, ...) MUST win over the file.
Verified by: rust/crates/sqlty-project/tests/flags.rs, rust/crates/sqlty-cli/tests/cli.rs

r[config.warnings]
A workspace MUST warn, once each, about what its own configurations and schemas could not
read or ignore, such as a sqruff `dialect` that differs from the database's. Warnings of
another workspace in the same process MUST NOT appear in it.
Verified by: rust/crates/sqlty-project/tests/workspace.rs::each_workspace_warns_about_its_own_sqruff_configuration

## Keys

r[config.keys]
The configuration keys are `dialect`, `version`, `driver`, `python`, `python-version`,
`schema`, `migrations`, `migration-tool`, `queries`, `query-format`, `rules`, `overrides`, `import-style`, `untyped`,
`json-types`, `param-types`, `row-style`, `preview`, `max-query-variants`,
`coerce-row-types`, `functions`, `types`, `deprecated-columns`, `tenancy`,
`format-command`, `extend`, `databases`, `baseline`, `exclude`, `extend-exclude` and
`respect-gitignore`. A new key MUST be added here, to `KEY_DOCS` in
`scripts/generate_docs.py`, and to every host that reads settings.
Verified by: tests/test_docs.py, tests/test_spec.py::test_the_specification_is_consistent

r[config.databases]
`[databases.NAME]` MUST give a set of files its own `dialect`, `schema`, `migrations`,
`version` and helpers. A database that sets `schema` or `migrations` takes neither from the
project's own table; one that sets neither takes the project's types but judges no
migration; `--migrations` applies to every database. A query MAY name its database in its marker (`--sql sqlty:db=NAME`), and a name
no database configures is `unknown-database`.
Verified by: tests/mdtest/check/named_databases.md, rust/crates/sqlty-cli/tests/native.rs::a_database_with_its_own_migrations_judges_no_inherited_ones, rust/crates/sqlty-project/tests/workspace.rs::a_database_takes_its_schema_and_migrations_as_a_pair

r[config.migrations]
`schema` names the state a database is in and `migrations` the steps that reach it; both
take files, directories and globs, and `--schema`/`--migrations` replace them. Directory and
glob matches MUST be read in natural order (digit runs compare as numbers, so `V2__` comes
before `V10__`). Types MUST come from `schema` when it is set, else from `migrations`
replayed in order, in every host; the two are not compared. Only `migrations` is judged by
the Migration, Schema style and Security rules (`r[diagnostics.migrations]`); `schema` never
is, whatever its first lines say. `sqlty check` judges the state (`tenant-policy`,
`permissive-policy`, `user-editable-policy`), so it keeps reading `schema`. Down migrations
kept in their own files are left out by the paths the user writes (`db/migrations/*.up.sql`);
the down section of a goose or dbmate file is not read (`r[diagnostics.migrations.sections]`).
A file of either, named on the command line, checks the project that configures it.
Verified by: rust/crates/sqlty-cli/tests/native.rs::migrations_are_judged_instead_of_the_schema, rust/crates/sqlty-cli/tests/native.rs::a_schema_without_migrations_is_never_judged, rust/crates/sqlty-project/tests/workspace.rs::schema_and_migrations_are_read_in_natural_order, rust/crates/sqlty-config/tests/config.rs

r[config.migration-tool]
`migration-tool` MUST be `"sqlx"` or `"golang-migrate"`, the tool that runs the files of
`migrations` that carry no goose or dbmate marker (`r[diagnostics.migrations.runner]`); any
other value is an error that lists them. A database takes its own, else the project's.
golang-migrate with `x-multi-statement=true` in its database URL, which SQLTy does not
read, runs each statement on its own: those projects leave the key unset.
Verified by: rust/crates/sqlty-config/tests/config.rs::an_unknown_migration_tool_lists_the_tools, rust/crates/sqlty-cli/tests/native.rs::a_database_takes_its_own_migration_tool

r[config.driver]
`driver` (and the ESLint `driver` option) MUST accept exactly the names of the host
language's driver definitions that declare value types, and reject any other value with an
error that lists them; a dialect the driver does not declare ignores it, as today
(`r[hosts.drivers.files]`).
Verified by: rust/crates/sqlty-config/tests/config.rs, rust/crates/sqlty-wasm/tests/query.rs::query_rejects_a_typescript_driver_of_another_dialect

r[config.types]
`[types]` MUST map a SQL type or a `table.column` to the Python type a converter above
the driver produces, in `rewrite` and `check` alike.
Verified by: tests/mdtest/type_inference/type_overrides.md

r[config.types.foreign-keys]
A `table.column` entry of `[types]` MUST also type each column whose foreign key references
that column, through any number of foreign keys, a composite key column by column. A column's
own entry wins, then the entry nearest along its foreign keys; a cycle ends the search. This
holds for every type an entry can name and in every host that reads `[types]`. The entries are
followed when the schema loads, in time linear in its foreign keys, and only when
`[types]` has a `table.column` entry. Several entries may name the same type.
Verified by: tests/mdtest/type_inference/type_overrides.md

r[config.types.referenced]
An entry on a foreign key column MUST also type the column it references, on through that
column's own foreign key, and every other column that references one of these
(`r[config.types.foreign-keys]`). It types only columns that `r[config.types.foreign-keys]`
leaves without an entry; where several entries reach the same column, or name it twice, the
first in the configuration wins. The entries of a file come before those of the file it extends,
and a database's before the project's. A column that is alone its table's primary key MUST NOT pass its type to the
column it references: it names a narrower entity, as `employees.id` does for `persons.id`.
Verified by: tests/mdtest/type_inference/type_overrides.md, rust/crates/sqlty-project/tests/workspace.rs::the_entry_nearest_a_file_types_a_shared_column

r[config.files.selection]
Walking a directory MUST skip the default excludes (`.venv`, `.git`, `node_modules`, ...),
`exclude` or its replacement, `extend-exclude`, and files `.gitignore` ignores unless
`respect-gitignore = false`. A file named on the command line MUST be processed unless
`--force-exclude` is given. A path that does not exist is an error.
Verified by: rust/crates/sqlty-project/tests/disk.rs, rust/crates/sqlty-python/tests/api/project_walk.rs, rust/crates/sqlty-cli/tests/cli.rs

r[config.python-environment]
The Python environment MUST be found from `--python`, then the `python` key, `VIRTUAL_ENV`,
a Conda environment, the nearest `.venv`, then `python3` on `PATH`; the Python package uses
the interpreter it runs in. An environment that comes with the checkout MUST only be read
(its version, `site-packages`), never run.
Verified by: rust/crates/sqlty-cli/tests/environment.rs
