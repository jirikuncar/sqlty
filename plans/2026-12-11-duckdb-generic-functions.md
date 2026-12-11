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

1. **Generator** (`scripts/generate_duckdb_rules.py`). DuckDB's catalog already states
   generic results symbolically; map them to result kinds without probing: `T[]` -> `T` is
   `@element(k)`, `T[]` -> `T[]` `@argument-type(k)`, `T[][]` -> `T[]` `@element(k)`,
   `MAP(K, V)` -> `K[]`/`V[]`/`V` the map kinds below, a concrete result a fixed type.
   Probe with `DESCRIBE` only overloads returning `ANY` and macros (untyped parameters:
   `list_reverse`, `list_slice`), with two element types (`INTEGER`, `VARCHAR`), keeping a
   kind only when both agree. Varargs `T` -> `T[]` (`list_value`) is a common type: typed
   in code like `[...]`. Zero-argument functions, volatile ones and macros
   (`function_type = 'macro'`) join; a `"NULL"` result stays untyped. Text results keep
   the generator's `VARCHAR`, as the 66 existing ones do.
2. **Nullability.** `SAMPLES`/`literal` gain list, map and struct samples so generic
   overloads are measured as concrete ones are; `MAY_FIND_NOTHING` narrows from
   `^map_|^struct_|element_at` to `map_extract`, `map_extract_value`, `struct_extract`,
   `list_position`, `list_indexof`, `list_element`, `list_extract`, `array_extract`.
3. **Type predicates and result kinds** (`compile.rs`): predicates `MAP` and `STRUCT`
   (`canonical()`/`family()` map them); kinds `@map-keys(k)`, `@map-values(k)`,
   `@map-value(k)`, `@field(k)` (a string literal names a field, an integer literal numbers
   one of an unnamed struct), `@struct-pack` and `@row`. Each cites a rule, per
   `.claude/rules/inference-rules.md`.
4. **Expressions** (`analyzer/expr.rs`, code because they are syntax): `{'k': v}`
   (`Expr::Dictionary`) builds `SqlType::Struct`; the tuple `(a, b)` builds `SqlType::Row`
   in DuckDB as it does in PostgreSQL; `list_value(...)` reuses `array_typed`; `x.a`
   resolves a column of relation `x`, else a field of struct column `x`, also `t.x.a` and
   `x.b.c` (`r[sql.types.duckdb-struct-fields]`); `m['k']` and `st['a']` give the value or
   field type (`r[sql.dialect.semantics]`, adr/0010).
5. **Session macros without parentheses** are identifiers when no column of that name is in
   scope; route them to the function rules by dialect and delete MySQL's hard-coded
   `current_user` branch in `analyzer/expr.rs`, so both dialects take one path.
6. **Tests.** `tests/test_duckdb_types.py` gains list, map and struct sample columns for
   generic probes and compares nullability, so the generated rules are checked against
   DuckDB; `make generate-duckdb-rules` refreshes `catalog.md`. Regenerate
   `scripts/compat/reports/sqlglot.md` and `functions_duckdb.md`.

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
  `current_setting`, `getvariable` (value-dependent, MUST stay unknown).
- `greatest`/`least`, `map_concat`, `struct_insert`/`struct_update`/`struct_concat`,
  `list_zip`, `map_entries`, unions (MAY stay unknown; follow-up).

## Risks

- A probe that agrees on two element types may still differ for a third (decimal width):
  the extended `tests/test_duckdb_types.py` compares types and nullability with DuckDB.
- `x.a`: a relation's column wins, then a struct field (DuckDB's per-column order); tested
  both ways, and a column named like a session macro wins over the macro.

## Open questions

None.
