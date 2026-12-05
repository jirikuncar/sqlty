# 0003. Bounded analysis of hostile input

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

Queries and schemas come from untrusted files and from the editor on every keystroke. A query the database would reject anyway can still be built to make an analyzer quadratic. Limits taken from the databases themselves cost nothing on real SQL and bound the worst case.

## Decisions

- A table or result may have at most 4096 columns, MySQL's limit, which is above PostgreSQL's 1600 and SQLite's default 2000. A wider one is left untyped rather than analyzed in quadratic time. [rust/crates/sqlty-sql/src/lib.rs:48](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/lib.rs#L48)
- A query binds at most 65535 parameters, because PostgreSQL's wire protocol counts them in 16 bits. [rust/crates/sqlty-sql/src/analyzer/params.rs:306](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/params.rs#L306)
- A merging join is expanded over at most the number of tables the dialects themselves allow (SQLite joins at most 64 tables, MySQL 61). Each merges up to `MAX_COLUMNS` columns, bounding the expansion. [rust/crates/sqlty-sql/src/analyzer/merged_star.rs:201](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/merged_star.rs#L201)
- Queries over a cap of words and symbols are not given to sqruff, because its parser takes seconds past a few thousand. [rust/crates/sqlty-format/src/lib.rs:44](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-format/src/lib.rs#L44)
- The search for the closing brace of a `\N{NAME}` escape is bounded to 128 bytes, since the longest Unicode name or alias is 88 bytes. Without the bound a run of unclosed `\N{` escapes makes the scan quadratic. [rust/crates/sqlty-python/src/rewriter.rs:650](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/rewriter.rs#L650)
- `items()` precomputes the closing parentheses and reads a subquery's items after skipping it, instead of searching for its `)` again at each nesting level, which would be quadratic in the nesting depth. [rust/crates/sqlty-sql/src/analyzer/definition.rs:480](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/definition.rs#L480)
- Suggestions for an unknown table only consider names sharing its first few characters, capped at a fixed number of candidates, so the catalog's name index finds them in O(log N + k) rather than scanning every table. [rust/crates/sqlty-sql/src/analyzer/resolve.rs:835](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/resolve.rs#L835)
- Relations narrower than 64 columns are scanned, because building a name index costs more than the lookups it saves. Only wider ones get an index. [rust/crates/sqlty-sql/src/analyzer/scope.rs:551](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/scope.rs#L551)
- `names_params` checks `\b{wrapper}\[` with a manual scan rather than a regex, so that no pattern is compiled for every module. [rust/crates/sqlty-python/src/check.rs:180](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/check.rs#L180)

## Consequences

A limit is the database's own or above it, so real SQL never hits one. Past a limit the result is untyped or skipped, never an error. The scaling tests in `tests/test_performance.py` and `sqlty-sql/tests/scaling.rs` catch a new quadratic path.
