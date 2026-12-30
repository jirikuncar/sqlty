# 0011. Nullability and narrowing

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

SQLTy proves columns non-null from `WHERE`, joins and constraints to type rows as `T` instead of `T | None`. A wrong proof is worse than none: it hides a `None` the code will meet. Identifier folding, nested scopes, placeholders and collations each make a naive proof wrong.

## Decisions

- Nullability facts are keyed by the identity the resolver gives a column (what `locate_column` resolves a quoted reference to), never raw text, so a condition on a column and a read of it agree whatever the identifier folding. [rust/crates/sqlty-sql/src/analyzer/nullability.rs:158](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/nullability.rs#L158), [rust/crates/sqlty-sql/src/analyzer/nullability.rs:735](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/nullability.rs#L735)
- Facts about whole expressions are discarded when entering a nested SELECT, because an expression does not record which relation its names bind to and the nested SELECT may rebind them to its own relations. [rust/crates/sqlty-sql/src/analyzer/nullability.rs:202](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/nullability.rs#L202)
- A placeholder reads as NULL during narrowing, so literals and placeholders learn nothing. Otherwise `WHERE id = %(id)s` would mark every NULL in the query as non-null. [rust/crates/sqlty-sql/src/analyzer/narrowing.rs:825](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/narrowing.rs#L825)
- Null-write checks treat a value filled from a parameter, also through `VALUES`, `unnest`, a CTE or a derived table, as of unknown nullability, since whether it is NULL is for the caller's Python types to decide. A `None` that takes one of these ways is not reported by any rule: the column it reaches is not traced back to the argument. The decision is per column: a query that reports a nullable write is analyzed once more with its parameters of unknown nullability, and only what that reading still reports stays, so row types keep `T | None` and other queries pay nothing. [rust/crates/sqlty-sql/src/analyzer/null_writes.rs:84](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/null_writes.rs#L84), [rust/crates/sqlty-sql/src/analyzer/null_writes.rs:177](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/null_writes.rs#L177)
- NULL writes to NOT NULL columns are checked for PostgreSQL only: SQLite and MySQL fill some NOT NULL columns given NULL (`rowid`, `AUTO_INCREMENT`), and a `BEFORE` row trigger may replace the value. [rust/crates/sqlty-sql/src/analyzer/null_writes.rs:23](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/null_writes.rs#L23)
- A column's values are narrowed by equality only where comparison is exact: MySQL compares with case-insensitive collations by default and a `citext` column ignores case, so narrowing there would be wrong. [rust/crates/sqlty-sql/src/analyzer/narrowing.rs:692](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/narrowing.rs#L692)
- A JSON extraction that may yield a JSON null is typed nullable even under `IS NOT NULL`, because psycopg loads a JSON null as `None` while SQL considers it NOT NULL. [rust/crates/sqlty-sql/src/analyzer/query.rs:823](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/query.rs#L823)

## Consequences

A new narrowing rule keys on resolved identity and says what it proves for each dialect. Where SQLTy cannot prove non-null, it types the column nullable. Tests cover the placeholder and nested-SELECT cases for every new rule.
