# DuckDB generic, struct and session functions

Requirements: `r[sql.types.duckdb-generic-functions]`, `r[sql.types.duckdb-structs]`,
`r[sql.types.duckdb-session]`. Touches `r[sql.types.rules]`, `r[sql.types.functions]`,
`r[sql.nullability.sound]` (still true). Mdtest: `tests/mdtest/duckdb/generic_functions.md`
(sections `mdtest:xfail` until each lands).

## Why

`scripts/generate_duckdb_rules.py` types only overloads with concrete parameter types, at
least one argument, no volatility and no macro. So DuckDB's generic list, map and struct
functions, `today()`, `uuid()` and the session macros (`current_user`, ...) are untyped,
about 100 of the 524 untyped names in `scripts/compat/reports/functions_duckdb.md`.

## Design

1. **Generator.** Probe each generic overload with two element types (`INTEGER`, `VARCHAR`;
   maps `MAP(VARCHAR, INTEGER)` and `MAP(INTEGER, VARCHAR)`) and keep the result kind both
   probes agree on: a fixed type, `@argument-type(k)`, `@element(k)`, `@array(k)`, or a new
   map kind. A name whose probes disagree with every kind stays untyped, as today. Also
   list zero-argument functions, volatile ones without side effects on the result type, and
   macros (`function_type = 'macro'`). Nullability is measured as today.
2. **Result kinds** (`compile.rs`): `@map-key(k)`, `@map-value(k)`, each optionally a list
   (`@array-of(...)` or two flat kinds, whichever keeps `compile.rs` smaller), and
   `@field(k)` for a struct field named by the string literal at `k`.
3. **Expressions** (`analyzer/expr.rs`): `{'k': v}` (`Expr::Dictionary`) and
   `struct_pack(k := v)` build `SqlType::Struct`; `row(...)` builds `SqlType::Row`;
   `st.a` resolves a struct field when no relation `st` is in scope (DuckDB's order);
   `m['k']` and `st['a']` subscripts give the value or field type.
4. **Session macros without parentheses** are identifiers in sqlparser; type them through
   the same rules as the call form, keyed by dialect (as MySQL's `current_user` already is).

## Hosts

Engine only. CLI, `sqlty server`, wasm playground, VS Code, ESLint and Go read the engine's
types and need no change (`r[hosts.parity]`). No Go or TypeScript code.

## Budget

Rules compile to static match arms; the new kinds are O(arguments), a field lookup
O(fields) on a struct the schema declared. No new pass. Measured with `make bench-ab`
(per-query CPU, x1 and x4) against main; expected within noise.

## Out of scope

- BigQuery and Spark syntax in the sqlglot report (`TIME_ADD`, `UNIX_*`, `TO_BASE32`,
  `SORT_ARRAY`, `STRUCT(1 AS a)`, empty `ARRAY()`): `r[sql.dialect.generic]` reads
  PostgreSQL, MySQL and SQLite only; `scripts/compat/README.md` says so. Its report is
  regenerated (the stale `ARRAY_REVERSE` rows drop out).
- Lambdas (`list_transform`, `list_filter`), `list_reduce`, `list_aggregate`,
  `current_setting`, `getvariable`, `greatest`/`least` (common type), `map_concat`,
  `struct_insert`/`struct_update`/`struct_concat`, `list_zip`, `map_entries`, unions.

## Risks

- A probe that agrees on two element types may still differ for a third (decimal width):
  `tests/test_duckdb_types.py` runs every generated rule against DuckDB.
- `st.a` as a field must not shadow a table `st`: tested both ways.

## Open questions

None.
