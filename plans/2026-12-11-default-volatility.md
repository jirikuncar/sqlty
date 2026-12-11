# Volatility of functions a new column's default calls

Requirement: `r[diagnostics.migrations.default-volatility]`, verified by
`tests/mdtest/check/migrations/default_volatility.md`. Closes gap 7 of the comparison pages
(`docs/vs-pgdeadbolt.md`: "Default that calls an unknown function").

## Today (main 67845c1)

`migrations.rs` keeps a hand list `VOLATILE` of 12 names; any other function is silent.
Misses verified on main: `make_code()` (unknown), `uuidv7()`, `uuidv4()` (PG 18 built-ins,
VOLATILE in `pg_proc.dat` REL_19_0), `array_shuffle()`, and a schema `plpgsql` function with
no volatility. Each rewrite was confirmed on PostgreSQL 16 by comparing `relfilenode` before
and after `ADD COLUMN`; `now()`, `CURRENT_USER`, `CURRENT_TIMESTAMP`, `txid_current()` (STABLE,
pgdeadbolt lists it as volatile) and an inlinable `LANGUAGE sql` function, even one declared
`VOLATILE`, kept it.

## Design

- **Built-ins.** `scripts/generate_function_catalog.py postgres` already reads `pg_proc.dat`
  for release numbers; it also writes `functions/postgres-volatility.txt`: each `proname` with
  `v` (every overload VOLATILE) or `m` (overloads differ). A name absent from the file and
  present in `pg_proc.dat` is non-volatile, so the file also lists every other name once as
  `s`, or `build.rs` gets a list of all names; whichever is smaller in the binary wins
  (about 3,000 names). `build.rs` compiles it to a sorted static slice; lookup is a binary
  search. The `uuid-ossp`/`pgcrypto` names of today's `VOLATILE` stay a hand list.
- **SQL value functions.** `CURRENT_TIMESTAMP`, `CURRENT_USER` and the other keyword forms
  parse as calls without parentheses; they are stable.
- **Created functions.** `Model` gains `functions: FxHashMap<String, Volatility>` keyed by
  the folded (schema-qualified when written so) name, filled from `CREATE [OR REPLACE]
  FUNCTION` in the baseline and in each migration before the statement that adds the column.
  Read from the token stream already made per statement (`LANGUAGE`, `IMMUTABLE`, `STABLE`,
  `VOLATILE` outside the body), so the baseline needs no extra parse.
- **Reporting.** `volatile_call` becomes `classify(expr) -> Option<Call>`: the first volatile
  call wins (`table-rewrite`, message unchanged); otherwise the first unclassified call gives
  `possibly-volatile-default`, a new rule page (group `migration`, severity `warn`, origin
  `Migration`, not fixable).
- Docs: `docs/vs-pgdeadbolt.md` (table row and "missing" list), `docs/migration-safety.md`
  table, `table-rewrite.md` (its list of volatile examples now comes from PostgreSQL).

## Hosts

Engine only (`sqlty-sql`). CLI `breaking` and every host that runs migration checks get it
through the rule registry; no Go or TypeScript change.

## Budget

Runs only for `ADD COLUMN ... DEFAULT` on a table with rows: one binary search per called
function. Recording created functions is a token scan of statements that start with
`CREATE [OR REPLACE] FUNCTION`. Query inference is untouched. Measured with an A/B of
`sqlty breaking` on a generated migration set (10k statements, mixed) and on the
`benchmarks` corpus, release builds, CPU and peak RSS; binary size of the CLI and wasm.

## Out of scope

- Other extensions' functions (hstore, pg_trgm, ...): unclassified, so they warn.
- `ALTER FUNCTION ... IMMUTABLE`, `DROP FUNCTION`: only `CREATE` is read.
- Judging the body of an inlinable `LANGUAGE sql` function.
- Overload resolution by argument types: a name whose overloads differ is unclassified.

## Open questions

1. A new rule `possibly-volatile-default` (warn), or the same `table-rewrite` with "may"
   wording (one severity for both)? Recommended: the new rule, so teams that know their
   functions can turn it off without losing `table-rewrite`.
