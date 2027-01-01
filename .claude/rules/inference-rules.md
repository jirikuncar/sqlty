---
paths:
  - "rust/crates/sqlty-sql/rules/**"
  - "rust/crates/sqlty-sql/build.rs"
  - "rust/crates/sqlty-sql/src/analyzer/inference.rs"
  - "tests/mdtest/type_inference/**"
  - "rust/crates/sqlty-sql/functions/**"
  - "scripts/generate_function_catalog.py"
---

# Inference rules

- Type operators, functions, aggregates and JSON accessors with `*.inference.toml` rules in
  `rust/crates/sqlty-sql/rules/`, not in Rust. `build.rs` compiles their signatures into
  tables. Format, lookup order and how to verify a reference:
  [`rules/README.md`](../../rust/crates/sqlty-sql/rules/README.md).
- A result that needs code (it depends on an argument's value) gets a `@` result kind in
  `compile.rs`, cited by the rule.
- Each rule has a one-sentence `reasoning` and a `reference` per database to the vendor
  page of the tested version: PostgreSQL 17 (or the release that added it), MySQL 8.4,
  SQLite 3, DuckDB 2.0. Check the published page and its `versions.<database>` and
  `docs.<database>`. The build fails without them.
- PostgreSQL resolves mixed types by category; `int` is not `Literal[1]`; booleans are not
  numbers.
- Each rule is asserted by a `-- rules:` mdtest line, in
  `tests/mdtest/type_inference/rule_coverage.md` if nowhere else
  (`test_every_inference_rule_is_asserted`).
- Rule lookup does not allocate (`rule_dispatch_does_not_allocate`).

## Function catalog

- `rust/crates/sqlty-sql/functions/<dialect>.txt` lists each built-in function's overloads
  for signature help. `scripts/generate_function_catalog.py` generates them from vendor
  docs and system catalogs: regenerate, never edit. `build.rs` compiles them into `sqlty_sql::signatures`.
