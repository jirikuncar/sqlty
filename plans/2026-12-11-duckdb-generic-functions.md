# DuckDB generic, struct and session functions

Requirements: `r[sql.types.duckdb-generic-functions]`, `r[sql.types.duckdb-generic-aggregates]`,
`r[sql.types.duckdb-struct-fields]`, `r[sql.types.duckdb-structs]`, `r[sql.types.duckdb-session]`. Touches `r[sql.types.rules]`, `r[sql.types.functions]`,
`r[sql.nullability.sound]` (still true). Mdtest: `tests/mdtest/duckdb/generic_functions.md`
(sections `mdtest:xfail` until each lands).

## Why

`scripts/generate_duckdb_rules.py` types only overloads with concrete parameter types, at
least one argument, no volatility and no macro. So DuckDB's generic list, map and struct
functions, `today()`, `uuid()` and the session macros (`current_user`, ...) are untyped,
about 100 of the 524 untyped names in `scripts/compat/reports/functions_duckdb.md`. One is
typed wrong: `max(x, 3)`, a list of the three largest, takes `MAX`'s rule and gets `x`'s type.

## Design

1. **Generator** (`scripts/generate_duckdb_rules.py`). DuckDB's catalog already states
   generic results symbolically; map them to result kinds without probing: `T[]` -> `T` is
   `@element(k)`, `T[]` -> `T[]` `@argument-type(k)`, `T[][]` -> `T[]` `@element(k)`,
   `MAP(K, V)` -> `K[]`/`V[]`/`V` the map kinds below, a concrete result a fixed type. A `T`
   that several parameters share is the common type of all of them (`list_append(T[], T)`):
   `@common-list`, below.
   Probe with `DESCRIBE` only overloads returning `ANY` and macros (untyped parameters:
   `list_reverse`, `list_slice`, `list_max`), with two element types (`INTEGER`, `VARCHAR`), keeping a
   kind only when both agree. Zero-argument functions, volatile ones and macros
   (`function_type = 'macro'`) join; a `"NULL"` result stays untyped. Text results keep
   the generator's `VARCHAR`, as the 66 existing ones do.
2. **Nullability.** `SAMPLES`/`literal` gain list, map and struct samples so generic
   overloads are measured as concrete ones are; `MAY_FIND_NOTHING` narrows from
   `^map_|^struct_|element_at` to `map_extract`, `map_extract_value`, `struct_extract`,
   `list_position`, `list_indexof`, `list_element`, `list_extract`, `array_extract`, `list_max`,
   `list_min`, `list_first`, `list_last`. A function that gives a value for a NULL list
   (`list_append`, `list_prepend`, `list_concat`) measures as `non-null`.
3. **Type predicates and result kinds** (`compile.rs`): predicates `MAP` and `STRUCT`
   (`canonical()`/`family()` map them); kinds `@map-keys(k)`, `@map-values(k)`,
   `@map-value(k)`, `@field(k)` (a string literal names a field, an integer literal numbers
   one of an unnamed struct), `@struct-pack`, `@row` and `@common-list` (a list of
   the common type of the arguments, a list argument by its element, as `[...]` is typed). Each cites a rule, per
   `.claude/rules/inference-rules.md`.
4. **Expressions** (`analyzer/expr.rs`, code because they are syntax): `{'k': v}`
   (`Expr::Dictionary`) builds `SqlType::Struct`; the tuple `(a, b)` builds `SqlType::Row`
   in DuckDB as it does in PostgreSQL; `x.a`
   resolves a column of relation `x`, else a field of struct column `x`, also `t.x.a` and
   `x.b.c` (`r[sql.types.duckdb-struct-fields]`); `m['k']` and `st['a']` give the value or
   field type (`r[sql.dialect.semantics]`, adr/0010).
5. **Session macros without parentheses** are identifiers when no column of that name is in
   scope; route them to the function rules by dialect and delete MySQL's hard-coded
   `current_user` branch in `analyzer/expr.rs`, so both dialects take one path.
6. **Aggregates.** The generator probes generic aggregates too: `ANY` -> `ANY` is
   `@argument(0)`, `ANY` -> `ANY[]` and `T` -> `T[]` are `@array(0)`. `min` and `max` have a
   hand-written rule, so a DuckDB rule for two arguments goes before it. `aggregate`
   nullability reads the ordering argument of `arg_max` and `arg_min`, not only the value.
7. **Tests.** `tests/test_duckdb_types.py` gains list, map and struct sample columns for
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
- NULL elements: `list_resize`, `list_select` and `list(x)` can put NULL in a list, and
  SQLTy types it `list[T]`, as it does PostgreSQL's `array_agg` of a nullable column.
- Lambdas (`list_transform`, `list_filter`), `list_reduce`, `list_aggregate`,
  `current_setting`, `getvariable` (value-dependent, MUST stay unknown).
- `list_sum`, `list_avg`, `median`, `quantile_cont`, `histogram`, `greatest`/`least`, `map_concat`, `struct_insert`/`struct_update`/`struct_concat`,
  `list_zip`, `map_entries`, unions (MAY stay unknown; follow-up).

## Risks

- A probe that agrees on two element types may still differ for a third (decimal width):
  the extended `tests/test_duckdb_types.py` compares types and nullability with DuckDB.
- `x.a`: a relation's column wins, then a struct field (DuckDB's per-column order); tested
  both ways, and a column named like a session macro wins over the macro.

- Types compare against the DuckDB in `uv.lock`. Every query of the mdtest has the same type in
  2.0.0 and 2.0.1, but 2.0.1 adds overloads (`TIMESTAMP_S`, `TIMESTAMP_NS`), so the bump
  (#2336) and this change both rewrite `catalog.inference.toml` and `catalog.md`: whichever
  lands second runs `make generate-duckdb-rules` again.
- Typing literals by SQL type (#2338) changes how DuckDB integer literals meet other types;
  build on top of it. DuckDB itself differs by function: with a `SMALLINT[]` `s`,
  `list_append(s, 1)` is `INTEGER[]` and `list_value(s[1], 1)` is `SMALLINT[]`.

## Open questions

Whether `r[sql.types.duckdb-generic-aggregates]` is in scope. The scope chosen on 11 December
names lists, structs and session functions; the same generator types the aggregates.
