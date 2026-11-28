---
paths:
  - "rust/crates/sqlty-sql/rules/**"
  - "rust/crates/sqlty-sql/build.rs"
  - "rust/crates/sqlty-sql/src/analyzer/inference.rs"
  - "tests/mdtest/type_inference/**"
---

# Inference rules

Operators, functions, aggregates and JSON accessors are typed by `*.inference.toml`
files in `rust/crates/sqlty-sql/rules/`, compiled by `build.rs` into static match arms.
Type a new function or operator with a rule, not in Rust: a rule carries its reference
and reasoning, and `--explain` shows it. When a result needs code (it depends on an
argument's value, say), add a `@` result kind to `compile.rs` and cite the rule.
[`rules/README.md`](../../rust/crates/sqlty-sql/rules/README.md) has the format, the
lookup order and how to verify a `reference`. Every rule needs a `reference` to
vendor documentation of the version the tests target, one per database
(`reference.postgres` for PostgreSQL 17, `reference.mysql` for MySQL 8.4,
`reference.sqlite` for SQLite 3, `reference.duckdb` for DuckDB 2.0), checked against the published page, and a one-sentence `reasoning`;
the build fails otherwise. `sqlty check --explain` and `-- rules:` mdtest
assertions show which rule typed a column; every rule needs one, in
`tests/mdtest/type_inference/rule_coverage.md` if nowhere else
(`test_every_inference_rule_is_asserted`). `rule_dispatch_does_not_allocate`
(`analyzer/inference.rs`) keeps rule lookup free of heap allocations.
