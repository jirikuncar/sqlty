# MariaDB and CockroachDB dialects

Requirements: new `r[sql.dialect.mariadb]` (+ `.returning`, `.sequences`, `.types`,
`.functions`, `.rejected`), `r[sql.dialect.cockroachdb]` (+ `.upsert`, `.historical`,
`.types`, `.functions`, `.rejected`), `r[sql.dialect.vendor-version]`,
`r[sql.dialect.mysql-returning]`; changed `r[sql.dialect.names]`, `r[sql.dialect.tiers]`,
`r[sql.placeholders.styles]`, `r[diagnostics.rules.schema-needed]`,
`r[hosts.python.types.drivers]`. MSSQL stays best effort (Jiri, 2026-12-11).

## Design

- `SqlDialect::MySql(MySqlFlavor)` and `Postgres(PgFlavor)` with `MySql`/`MariaDb` and
  `Postgres`/`CockroachDb` flavors, not new top-level variants: each of the ~220 existing
  matches either fails to compile or becomes `MySql(_)`, so none silently drops a new
  dialect; only the differences name the flavor.
- Parsing, through the existing `MySql` and `Postgres` parser wrappers plus token rewrites
  before parsing, as `ON CONFLICT DO SELECT` does (no sqlparser change):
  - MariaDB: `NEXT VALUE FOR s` / `PREVIOUS VALUE FOR s` to `NEXTVAL(s)` / `LASTVAL(s)`;
    the first argument of the sequence functions is a sequence name, not a column.
  - CockroachDB: `UPSERT INTO t (cols)` to `INSERT INTO t (cols)` plus `ON CONFLICT (pk) DO
    UPDATE SET c = EXCLUDED.c` per listed column; `AS OF SYSTEM TIME <expr>` removed after
    recording whether it was top level.
  - Each is one pass over the query's tokens.
- Schema: MariaDB `CREATE SEQUENCE` into the catalog (the PostgreSQL loader already has
  sequences); CockroachDB `rowid` column on tables without a primary key, `INT`/`SERIAL`
  widths.
- Catalogs:
  - `functions/mariadb.txt` from `mysql.help_topic` of MariaDB 12.3 (its own reader:
    MariaDB topics start with a description, not the syntax; URLs are mariadb.com/docs).
  - `functions/cockroachdb.txt` from `crdb_internal.builtin_functions` of CockroachDB 26.4
    (needs `SET allow_unsafe_internals = true`; `pg_catalog.pg_proc` has the same 2315
    rows), typed signatures such as `(val: int) -> string`, like DuckDB's catalog.
- Rules: `dialects.toml` gains `mariadb` extends `mysql` and `cockroachdb` extends `postgres`.
  MariaDB-only functions get hand-written rules citing mariadb.com (every catalog function
  typed, as for MySQL). CockroachDB rules are generated from the catalog's result types, as
  `scripts/generate_duckdb_rules.py` does, and shadow PostgreSQL's where the result differs;
  plus an operator rule for integer `/`. `src/docs.rs` lists both manuals (unversioned).
- Rejections: per-flavor `rejected-query` checks for the listed constructs, and `RETURNING`
  for MySQL.

## Hosts

The dialect is a string every host passes to the engine; no Go or TypeScript change. The
Python host compares the dialect in places that must take the base dialect: `checker.rs`
(`mysql-sql-marker`, the `-- sql` marker the `stale-rewrite` fix writes), `check.rs`
(SQLAlchemy parameter checks, `%`/`?` placeholder reading, PostgreSQL parameter typing and
the `$0` marker), `locate.rs`, `analyses.rs`, `json_types.rs` (psycopg decodes CockroachDB
JSONB too). Docs: `sqlty --help`, docs/reference/configuration.md, engine.md, the
`mysql-sql-marker`, `rejected-query` and `unknown-table` rule pages, and docs/vs-go-jet.md
and docs/vs-kysely.md, which list these dialects as missing.

## Budget

Flavors add match arms, not work per query; the token rewrites run only on queries holding
their keyword. Measured with `make bench-ab` on the postgres and mysql corpora (no change
expected) and on the two mdtests' queries (each under 100 µs).

## Other tools

- SQLFluff 4.6 has a `mariadb` dialect; sqlglot 30.40 has neither (MariaDB is `mysql`).
- Prisma's datasource has `provider = "cockroachdb"`; MariaDB is `provider = "mysql"`.
- Scythe accepts `engine = "cockroachdb"` or `"crdb"` and reads it as PostgreSQL alone.

## Out of scope

- MSSQL beyond today's best effort.
- `version` for both dialects (a configuration error until their catalogs name releases).
- MariaDB Oracle mode (`sql_mode=ORACLE`); CockroachDB multi-region DDL (`LOCALITY`,
  `REGIONAL BY ROW`) beyond skipping it in schemas.

## Risks

- MariaDB help topics may name fewer functions than its documentation; a function the server
  runs and the catalog lacks would be a false `unknown-function`. Checked against the server
  when the catalog is generated.
- Driver types are hand-checked (PyMySQL 1.1 on MariaDB 12.3.4, psycopg 3 on CockroachDB
  26.4.2) until CI runs both servers in `tests/test_driver_values.py`.

## Decisions

Jiri approved the delta as proposed (2026-12-11): `version` is a configuration error with
both dialects, no `crdb` alias, and `mysql` + `RETURNING` is `rejected-query`.

## As built

- Operator rules now take the dialect's own rules before the extended dialect's, as
  functions do; only `mariadb` and `cockroachdb` may extend (`rules/compile.rs`).
- `scripts/generate_cockroachdb_rules.py` writes the CockroachDB rules and their mdtest;
  `tests/test_cockroachdb_rules.py` checks both are current when `SQLTY_COCKROACHDB_DSN`
  is set. The catalog adds the forms CockroachDB parses rather than lists (`coalesce`,
  `nullif`, `grouping`, `row`, ...).
- MariaDB rules come from types probed on MariaDB 12.3.4; `PERCENTILE_CONT`/`DISC` stay
  with the code that types them for MySQL.
- `COLUMN_GET(c, n AS T)` is read as `CAST(COLUMN_GET(c, n) AS T)`; a `CAST` column's
  `--explain` names the rule of its operand's nullability.
- Messages name the database: `SqlDialect::database()` gives `MariaDB`, `CockroachDB`.

## Left

- `DROP SEQUENCE` and `ALTER SEQUENCE` in MariaDB schemas are not read.
- MariaDB `ST_` functions follow MySQL's strict rules while some aliases return `NULL`.
- No CI job runs MariaDB or CockroachDB, so `tests/test_cockroachdb_rules.py` (catalog and
  rules current) runs only locally with `SQLTY_COCKROACHDB_DSN`.
