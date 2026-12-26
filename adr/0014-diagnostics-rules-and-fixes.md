# 0014. Diagnostics, rules and fixes

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

A diagnostic that is wrong or a fix that is a guess costs more trust than a missed one. Rules run on schemas without keys, on partial knowledge and in editors that apply one quick fix at a time. Rule definitions are compiled from files, so their order must not decide behaviour silently.

## Decisions

- SQL the database rejects is an error and SQL SQLTy cannot type is a warning. `unproven-join` is off by default, because a schema without keys would report every join, and `entity-mismatch` is opt-in. [tests/test_name_rules.py:5](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/test_name_rules.py#L5)
- A misspelled-name suggestion returns nothing on a tie, including the same name in two tables, so a guess is never offered as a fix. [rust/crates/sqlty-sql/src/analyzer/suggest.rs:3](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/suggest.rs#L3)
- When the row type of a query cannot be inferred, the rewriter leaves the string unwrapped instead of writing `SQL[Any]`, because an `Any` row type gives no checking. Only with the untyped option do such row-returning queries become `SQL[UNTYPED]`. [rust/crates/sqlty-python/src/rewriter.rs:368](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/rewriter.rs#L368)
- Each fix carries the imports its new names need, although the fixer adds them once for all fixes, so that one fix applied alone (an editor quick fix) leaves code that runs. [rust/crates/sqlty-python/src/checker.rs:177](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/checker.rs#L177)
- Within one tier, inference rules for the same operator that match the same operands must agree unless an earlier rule decides them first. The earlier rule wins, so a covered later rule would never apply, and a partial overlap would let file order decide the result silently. [rust/crates/sqlty-sql/rules/compile.rs:846](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/rules/compile.rs#L846)
- PostgreSQL cannot build an index on a partitioned table `CONCURRENTLY`, so `missing-concurrently` does not fire for partitioned tables. The safe recipe is to build the index on each partition, then on the parent with `ON ONLY`, which leaves it invalid and empty until attached. [rust/crates/sqlty-sql/src/migrations.rs:1593](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/migrations.rs#L1593)
- A table whose row-level security policies pin a tenant key to a session value for every command, with `FORCE ROW LEVEL SECURITY`, is treated as scoped by the database itself, following the PostgreSQL row security documentation (ddl-rowsecurity, version 17). [rust/crates/sqlty-sql/src/catalog/policies.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/catalog/policies.rs#L1)
- Rule page front matter is written as YAML `key: value` lines for the docs site, with values restricted to TOML-compatible quoted strings, integers and booleans, so the rule compiler can parse them with a TOML reader. [rust/crates/sqlty-rules/compile.rs:143](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-rules/compile.rs#L143)
- Rules written as SQL patterns live in `rust/crates/sqlty-sql/patterns/<rule>.toml`, not in page front matter, whose flat `key: value` lines cannot hold lists of patterns. [rust/crates/sqlty-sql/patterns/compile.rs](../rust/crates/sqlty-sql/patterns/compile.rs)
- The patterns are one table-driven automaton over words, not a tree automaton: a call inside a comparison is a word sequence matched while the comparison is open, so a stack of open comparisons covers any depth. A table answers whether a statement matches; the text of a message is read only after it does. [rust/crates/sqlty-sql/patterns/automaton.rs](../rust/crates/sqlty-sql/patterns/automaton.rs)
- JSON output is two-space indented ASCII with a trailing newline, so that a redirected stdout in any encoding can take it. [rust/crates/sqlty-cli/src/lib.rs:1255](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-cli/src/lib.rs#L1255)

## Consequences

A new rule that would fire on schemas without keys is off by default. Suggestions and fixes are offered only when unambiguous. The rule compiler rejects overlapping rules; keep it that way.
