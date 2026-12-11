# Django migrations as schema

Requirements: `r[sql.schema.text]`, `r[core.inputs]`, `r[diagnostics.migrations]` (changed),
`r[sql.schema.django]`, `.names`, `.types`, `.order`, `.warnings`, `.selection`,
`.not-judged` (new). Acceptance: `tests/mdtest/schema/django_migrations.md` (xfail until
done).

Django has no database-free DDL export: `sqlmigrate`, and `MigrationLoader(None)` with
`schema_editor(collect_sql=True)`, connect to PostgreSQL to render DDL (Django 6.1.4,
psycopg 3). Prisma needs no code: `schema = "prisma/migrations"` already works, and
`prisma migrate diff --from-empty --to-schema ... --script` runs offline (Prisma 7.10.1).

## What other tools do

No tool found reads Django migrations without running Django:

- [Atlas Django provider](https://github.com/ariga/atlas-provider-django) runs
  `python manage.py atlas-provider-django --dialect ...` inside the project, from the models of
  every installed app (`--apps` narrows them), with a Docker dev database for diffs.
- [django-migration-linter](https://github.com/3YOURMIND/django-migration-linter/blob/HEAD/docs/usage.md)
  and Squawk's Django usage lint the output of `sqlmigrate`, which needs a database connection.
- [django-fake-database-backends](https://pypi.org/project/django-fake-database-backends)
  made `sqlmigrate` work offline, but its last release (0.1.1, 2018) supports Django 1.11-2.0,
  and it still imports the project.

Reading the migrations statically is the only way that keeps `r[core.no-exec]`. Tools that run
Django see every installed app, contrib apps included, which argues for open question 2.

## Design

- A pass in `sqlty-python` reads every schema `.py` file with the ruff parser it already
  has and takes the literal `operations` of its `Migration` class: one walk per file, then one
  ordering pass over all files (`dependencies`, ties by path, `replaces` dropping what it
  stands for).
- The operations change one model map (app, model -> table, fields). After the last
  migration it emits one `CREATE TABLE` per model and per many-to-many table, then the
  `RunSQL` text in migration order. One state machine: renames, retypes and primary key
  changes resolve in the map, and relation types are looked up once at the end, in O(1).
- Field types: the `data_types` and `rel_db_type` of Django 6.1.4's `postgresql`, `mysql`
  and `sqlite3` backends, copied into a Rust table that cites the version; the oracle test
  catches drift. No generator script, no Django dev dependency.
- The DDL is joined after the `.sql` text before `load_schema`, so the catalog, linear
  loading, diagnostics and rules stay as they are. Warnings point at the `.py` file.
- Selection: `schema_files` keeps a directory entry `.sql`-only; a path or a `.py` glob
  returns `.py` files. Same rule as the `.py` entries planned for the `migrations` key
  (#2094 follow-up 3).

## Hosts (`r[hosts.parity]`)

The engine reads a `.py` schema file wherever it receives schema files with their names, so
hosts pass names, not logic.

| Host | Change |
|------|--------|
| CLI, `sqlty server`, `sqlty.core`, `sqlty-vet` | none: `sqlty-project` reads the files |
| VS Code web | already sends `schemaFiles` (name, offset); the engine splits by them |
| VS Code desktop | the file watcher also watches the `.py` files `schema` names |
| ESLint plugin | sends its file names like VS Code web (a few lines, no logic) |
| Playground | schema is SQL typed in the page: unchanged |

## Stages

1. PostgreSQL with the model, field, rename and `RunSQL` operations; CLI and server.
2. SQLite and MySQL, squashed migrations, `SeparateDatabaseAndState`, long names, warnings.
3. VS Code and ESLint, docs recipes (Django, Prisma), oracle test.

## Budget

No change to per-query time: the catalog is the same. Schema loading adds one parse per
migration file. Measured with `make bench-ab` on a synthetic project of 50 apps x 40
migrations (2,000 files), CPU and RSS of `sqlty check` against the same schema as a
`pg_dump`; 4x the migrations must cost under 5x (`r[sql.schema.linear]`).

## Tests

- The mdtest above (PostgreSQL, SQLite, MySQL; squash; moved model; long names).
- `rust/crates/sqlty-project/tests/workspace.rs`: one warning each for a `.py` file without
  `Migration`, a non-literal `operations`, an unknown operation (`r[sql.schema.django.warnings]`).
- `rust/crates/sqlty-project/tests/disk.rs`: directory entries skip `.py`
  (`r[sql.schema.django.selection]`).
- `tests/mdtest/check/` breaking section: a Django `AlterField` between two revisions is
  reported, no migration rule fires (`r[sql.schema.django.not-judged]`).
- Oracle in the compat job: apply the mdtest migrations to PostgreSQL with Django, `pg_dump`,
  and compare the catalog with sqlty's (skipped locally without PostgreSQL).
- Docs: `docs/recipes/django.md` and `docs/recipes/prisma.md` (mdtests), and the "What
  SQLTy is missing" lines in `docs/vs-django.md` and `docs/vs-prisma-typedsql.md`.

## Out of scope

- Reading `models.py` or `schema.prisma`.
- Migration rules on Django operations (`RunSQL` text is #2094 follow-up 3).
- Django's contrib apps: their migrations are read only when the user lists them.
- Oracle and DuckDB dialects; `DEFAULT_AUTO_FIELD` from settings (a many-to-many table's
  `id` is a `BigAutoField`, the global default since Django 6.0 and the project template's
  since 3.2).

## Risks

- Third-party fields (`django-money`, `PhoneNumberField`) are unknown columns until a user
  types them with `[types]`.
- Hand-written migrations that build operations in loops or helpers are not read; only
  literal `operations = [...]` lists are.

## Open questions

1. Read `.py` files named in `schema` only, or also add them to the `migrations` key of #2094?
2. Map Django's contrib apps (`auth_user`, `django_content_type`, ...) from a bundled copy
   of their migrations, so queries on them work without listing site-packages? Leaning yes:
   the tools above see them because they run Django.
