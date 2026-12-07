# 0005. Analyze each query once

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

One query feeds several checks (row type, parameters, `select_star`, tenancy) and several walks (type, nullability, JSON shape). Each walk needs the same parse and the same subquery columns. Recomputing them per check multiplies cost; recomputing per nesting level makes it exponential.

## Decisions

- Each marked query's analysis is cached by its text, so that no check step parses the same query twice. [rust/crates/sqlty-python/src/checker.rs:249](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/checker.rs#L249)
- Parameter checks analyze every call's query first, because `select_star` analyzes them anyway; doing it up front lets the parameter checks reuse the cached parse tree. [rust/crates/sqlty-python/src/check.rs:552](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/check.rs#L552)
- The query text built for wrapped calls is spelled exactly as the module's other checks analyze it (with the `--sql` marker line, or trimmed when the query follows the marker on the same line), so the cached analysis is shared rather than recomputed. [rust/crates/sqlty-python/src/checker.rs:935](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/checker.rs#L935)
- The parse of the original SQL is shared with the rewritten text except when the SQL contains `%%`, because the rewrite unescapes `%%s` to `%s`, which a parse of the rewritten text would read as a placeholder. [rust/crates/sqlty-sql/src/analyzer/params.rs:234](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/params.rs#L234)
- Each scalar subquery is analyzed once per context and memoized, because type, nullability and JSON shape are three walks that each need the subquery's columns. Without the memo a subquery nested d levels deep is analyzed 2^d times. [rust/crates/sqlty-sql/src/analyzer/memo.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/memo.rs#L1)
- The typing orders of SQLite `WITH`s are cached by address, so one walk of an outer `WITH` finds the orders of all nested ones and nesting costs no repeated walks. Each cached order keeps its CTE names, since a `WITH` that reuses the address of a dropped one must be told apart from it. [rust/crates/sqlty-sql/src/analyzer/ctes.rs:17](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/ctes.rs#L17), [rust/crates/sqlty-sql/src/analyzer/ctes.rs:22](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/ctes.rs#L22)
- Tenant-scope results for CTE and derived-table SELECTs are keyed by the SELECT's address, because the analysis meets the same SELECTs again under every clone of the analyzer. [rust/crates/sqlty-sql/src/analyzer/tenancy.rs:79](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/tenancy.rs#L79)
- `Scope` caches only the first outer scope it is combined with, because a second outer scope is rare. Later ones are recomputed rather than cached. [rust/crates/sqlty-sql/src/analyzer/scope.rs:142](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/scope.rs#L142)
- `check --watch` keeps each module's result until a `.py` edit could change it: the edited module, every module whose text spells the last name of a module already dropped, and every module under a package whose `__init__.py` was dropped, repeated for at most four rounds, after which every result is dropped. A module reads another only through a name it spells, or through `from . import` of its package; anything else (a helper, an alias, a configuration, a schema) drops every result. [rust/crates/sqlty-project/src/workspace.rs:321](https://github.com/jirikuncar/sqlty/blob/main/rust/crates/sqlty-project/src/workspace.rs#L321)
- The sqruff linter is built once per thread and reused, because building its rules takes about a second. [rust/crates/sqlty-format/src/lib.rs:218](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-format/src/lib.rs#L218)

## Consequences

A new check reads the cached analysis and builds its query text the way the others do. A cache keyed by address also checks identity, since addresses are reused. Benchmarks on nested subqueries and CTEs show any lost memo as exponential time.
