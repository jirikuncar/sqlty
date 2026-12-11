# Volatility of functions a new column's default calls

Requirement: `r[diagnostics.migrations.default-volatility]`, verified by
`tests/mdtest/check/migrations/default_volatility.md` and the new rule page
`docs/reference/rules/unknown-default-volatility.md`. Closes gap 7 of the comparison pages
(`docs/vs-pgdeadbolt.md`: "Default that calls an unknown function").

## Today (main 67845c1)

`migrations.rs` keeps a hand list `VOLATILE` of 12 names matched on the last name part; any
other function is silent. Misses verified on main: `make_code()` (unknown), `uuidv7()`,
`uuidv4()` (PG 18, VOLATILE in `pg_proc.dat` REL_19_0), `array_shuffle()`, pgcrypto's
`pgp_*_encrypt*`, and a schema `plpgsql` function with no volatility. Each was confirmed on
PostgreSQL 16 by comparing `relfilenode` before and after `ADD COLUMN` on a table with rows;
`now()`, `CURRENT_USER`, `CURRENT_TIMESTAMP`, `txid_current()` (STABLE; pgdeadbolt lists it as
volatile) and inlinable SQL-language functions, even ones declared `VOLATILE`, kept it.

## Design

- **Built-ins.** `functions/postgres.txt` (the signature catalog) gains the volatility of
  each overload from `pg_proc.dat` of the same tag, as a field
  `scripts/generate_function_catalog.py` writes and `functions/compile.rs` reads. Lookup is
  the existing `signatures(Postgres, name)` filtered by `accepts(args)`. Names in
  `pg_proc.dat` that the documentation does not list (about 2,000, mostly internal) are left
  out: they are unclassified. Only `ts_rewrite` has overloads that differ; argument count
  settles it.
- **SQL syntax functions.** `COALESCE`, `NULLIF`, `GREATEST`, `LEAST` and the
  `CURRENT_*`/`LOCALTIME*`/`USER` forms are not `pg_proc` entries; a short hand list, the
  same one the spec names.
- **Extensions.** The `uuid-ossp`/`pgcrypto` hand list replaces `VOLATILE`, with both
  volatilities (10 volatile, 22 immutable, checked on PostgreSQL 16), matched on the last name
  part.
- **Created functions.** `Model` gains `functions: FxHashMap<String, Volatility>`, keyed as
  the catalog keys functions (`search_path` resolution of `catalog/loader.rs`), filled from
  `CREATE [OR REPLACE] FUNCTION` statements of the baseline and each migration in order,
  read from the statement's tokens: `IMMUTABLE`/`STABLE`/`VOLATILE`, and `LANGUAGE sql`,
  `RETURN` or `BEGIN ATOMIC` outside the body. Overloads of a created name are not told apart:
  the last `CREATE` wins.
- **Reporting.** `volatile_call` becomes a classification of each call in source order: the
  first volatile call gives `table-rewrite` (message unchanged), otherwise the first
  unclassified one gives `unknown-default-volatility`.
- Docs: `docs/vs-pgdeadbolt.md` (table row and "missing" list), `docs/migration-safety.md`
  table, `table-rewrite.md` (its volatile examples now come from PostgreSQL),
  `make generate-docs` for `rules.md`.

## Hosts

Engine only (`sqlty-sql`). CLI `breaking` and every host that runs migration checks get it
through the rule registry; no Go or TypeScript change.

## Budget

Runs only for `ADD COLUMN ... DEFAULT` on a table with rows: one catalog lookup per call.
Recording created functions is a token check of statements that start with
`CREATE [OR REPLACE] FUNCTION`. Query inference is untouched; the catalog grows by one byte
per overload. Measured with an A/B of `sqlty breaking` on a generated migration set (10k
statements, mixed) and of `make bench-ab`, release builds, CPU and peak RSS; CLI and wasm size.

## Out of scope

- Other extensions' functions (hstore, pg_trgm, ...): unclassified, so they warn.
- `ALTER FUNCTION ... IMMUTABLE`, `DROP FUNCTION`: only `CREATE` is read.
- Judging the body of an SQL-language function; a non-inlinable one (`SECURITY DEFINER`,
  `SET ...`) stays unclassified though PostgreSQL treats it as volatile.
- Other rewrite causes sqlty does not see (verified on PostgreSQL 16): a domain with a `CHECK`
  constraint as the column type, and a user operator backed by a volatile function.
- The configured PostgreSQL `version`: the newest release's catalog is used.
