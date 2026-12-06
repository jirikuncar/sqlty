# 0006. Copy-on-write analyzer state

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

The analyzer clones its state at every SELECT, subquery, CTE and `CASE` branch. Most clones add nothing. A deep copy per clone makes nesting quadratic, and a stray live copy forces `Rc::make_mut` to copy what would otherwise be extended in place.

## Decisions

- The maps of CTE and derived-table columns are held behind shared pointers and cloned for every SELECT, subquery and CTE the analyzer enters. An insert copies only the pointer map when it is shared, so descending into a subquery stays cheap. [rust/crates/sqlty-sql/src/analyzer/scope.rs:471](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/scope.rs#L471)
- Nullability and narrowing facts of a query and of the expressions and subqueries inside it share their lists, since most add nothing. Cloning is a reference count, and a list is copied only when an item is added, because facts a `CASE` relearns at each `WHEN` would otherwise copy all of them each time. [rust/crates/sqlty-sql/src/analyzer/nullability.rs:60](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/nullability.rs#L60), [rust/crates/sqlty-sql/src/analyzer/narrowing.rs:60](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/narrowing.rs#L60)
- Shared fact lists are rebuilt with `Rc::make_mut` only when they contain something to remove, so lists shared between clones stay shared instead of being copied on every nested SELECT. [rust/crates/sqlty-sql/src/analyzer/nullability.rs:185](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/nullability.rs#L185)
- `CASE` analysis drops the branch facts before learning from the next `WHEN`, so the shared lists are uniquely owned and extended in place rather than copied for each branch. [rust/crates/sqlty-sql/src/analyzer/nullability.rs:1237](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/nullability.rs#L1237)
- The per-CTE analyzer clone is dropped before the outer analyzer gains the CTE, because a live copy would force each insert to copy all CTEs so far. [rust/crates/sqlty-sql/src/analyzer/query.rs:236](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/query.rs#L236)
- The analyzer hashes expressions structurally with `FxHasher` instead of SipHash, because hash flooding does not apply to a query being analyzed. [rust/crates/sqlty-sql/src/analyzer/hashing.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/hashing.rs#L1)
- Expression keys are two independent 64-bit hashes (128 bits), so distinct expressions of one query collide with negligible probability. Facts hold these keys instead of cloned expressions, because cloning every sub-expression of a condition costs more than the lookups save. [rust/crates/sqlty-sql/src/analyzer/hashing.rs:14](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/hashing.rs#L14)
- The second hash is foldhash's quality hasher with a fixed seed: a different algorithm from Fx keeps the halves independent, and the fixed seed makes a collision reproducible across runs. SipHash gave the same at several times the cost.

## Consequences

A change keeps clones cheap: drop a clone before mutating the original, and call `Rc::make_mut` only when something changes. Allocation counts in the benchmarks show a regression before wall time does.
