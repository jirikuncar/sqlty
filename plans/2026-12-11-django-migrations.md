# Django migrations as schema

Requirements: `r[sql.schema.text]` (changed), `r[sql.schema.django]`,
`r[sql.schema.django.selection]`, `r[sql.schema.django.not-judged]` (new). Acceptance:
`tests/mdtest/postgres/schema/django_migrations.md` (xfail until done).

Django has no database-free DDL export: `sqlmigrate`, and `MigrationLoader(None)` with
`schema_editor(collect_sql=True)`, connect to PostgreSQL to render DDL (Django 6.1.4,
psycopg 3). Prisma needs no code: `schema = "prisma/migrations"` already works, and
`prisma migrate diff --from-empty --to-schema ... --script` runs offline (Prisma 7.10.1).

## Design

- A pass in `sqlty-python` reads every schema `.py` file with the ruff parser it already
  has, takes the `Migration` class, and turns its operations into DDL for the dialect:
  one walk per file, then one ordering pass over all files (`dependencies`, then file name,
  `replaces` dropping what it stands for). Model state (table, columns, primary key type)
  lives in one map, so a relation resolves in O(1).
- Field types come from a table generated from Django's backends
  (`scripts/generate_django_types.py`, like `generate_stdlib_types.py`): `data_types` and
  `rel_db_type` per field class for `postgresql`, `mysql`, `sqlite3`. The script records the
  Django version.
- The DDL joins the `.sql` text before `load_schema`, so the catalog, linear loading,
  diagnostics and every rule stay as they are. Statements it produces carry no source
  positions; schema warnings point at the `.py` file.
- Selection: `schema_files` keeps a directory entry `.sql`-only; a path or a `.py` glob
  returns `.py` files, which the reader takes instead of the SQL loader. Same rule as the
  `.py` entries planned for the `migrations` key (#2094 follow-up 3); the dispatch by
  extension is one place for both keys.

## Hosts (`r[hosts.parity]`)

| Host | Change |
|------|--------|
| CLI, `sqlty server`, `sqlty.core`, `sqlty-vet` | none beyond `sqlty-project` reading settings |
| ESLint plugin | joins schema text in JS; `.py` files go through one new engine call, no logic in JS |
| Playground, VS Code web | schema is SQL text typed by the user: out of scope |

## Budget

No change to per-query time: the catalog is the same. Schema loading adds one parse per
migration file. Measured with `make bench-ab` on a synthetic project of 50 apps x 40
migrations (2,000 files), CPU and RSS of `sqlty check` against the same schema as a
`pg_dump`; 4x the migrations must cost under 5x (`r[sql.schema.linear]`).

## Tests

- The mdtest above (PostgreSQL, SQLite, MySQL; squash; not-a-migration).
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
- Oracle and DuckDB dialects; `DEFAULT_AUTO_FIELD` from settings (the generated
  `id` of a many-to-many table is `bigint`, Django's project default since 3.2).

## Risks

- Third-party fields (`django-money`, `PhoneNumberField`) are unknown columns until a user
  types them with `[types]`.
- Hand-written migrations that build operations in loops or helpers are not read; only
  literal `operations = [...]` lists are.

## Open questions

1. Read `.py` files named in `schema` only, or also add them to the `migrations` key of #2094?
2. Map Django's contrib apps (`auth_user`, `django_content_type`, ...) from a bundled copy
   of their migrations, so queries on them work without listing site-packages?
