# 0004. Stack depth and stack segments

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

The Python parser and the SQL analyzer recurse once per nesting level. Nesting is user-controlled, so recursion must not overflow, and a thread's default stack differs between rayon (2 MiB), the main thread and hosts such as Python. Growing a stack costs a new mapping, so threads that do it for every module are slow.

## Decisions

- The analyzer's recursion keeps a red zone free and moves to a new stack segment when less is left, so an expression nested `MAX_DEPTH` (1000) levels deep fits on whatever thread calls it. [rust/crates/sqlty-ext/src/lib.rs:368](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-ext/src/lib.rs#L368)
- Expression nesting is capped at `MAX_DEPTH`, because sqlparser reads chains such as `a OR b OR ...` without limit and their depth bounds the stack and time the analysis takes. [rust/crates/sqlty-sql/src/analyzer/preprocess.rs:368](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/preprocess.rs#L368)
- Set operations are capped at `MAX_DEPTH` along any path of nested queries, because sqlparser reads `a UNION b UNION ...` without limit and the analyzer's walks recurse once per operation. [rust/crates/sqlty-sql/src/analyzer/preprocess.rs:435](https://github.com/jirikuncar/sqlty/blob/199c73e/rust/crates/sqlty-sql/src/analyzer/preprocess.rs#L435)
- A rejected SQL tree is taken apart without recursion, expression by expression and query by query, because its drop recurses once per level.
- sqlparser drops the tree of a statement with a syntax error itself, so SQL is parsed on a stack of 64 bytes per byte of source, and SQL over 8 MiB is not parsed. A drop takes about 64 bytes per level, and a level at least two bytes of source.
- Array types are capped at `MAX_DEPTH` dimensions before parsing, because sqlparser reads `int[][]...` without limit into one box per dimension and even dropping that tree recurses.
- Module parsing and checking use a dedicated rayon pool whose threads start with a `STACK_SEGMENT` (16 MiB) stack. With rayon's default 2 MiB stacks every module would fall below the parser's and analyzer's 2 MiB red zone, and `stacker::maybe_grow` would map a new segment for each one. The pool is absent in a forked child, where the parent's threads do not exist. [rust/crates/sqlty-ext/src/lib.rs:1804](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-ext/src/lib.rs#L1804), [rust/crates/sqlty-ext/src/lib.rs:374](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-ext/src/lib.rs#L374)
- The workspace check threads run with 32 MiB stacks, well above the analyzer's 2 MiB red zone, so deep recursion has room before it grows the stack by segments. [rust/crates/sqlty-project/src/workspace.rs:1125](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-project/src/workspace.rs#L1125)
- Parsing runs on a stack grown in proportion to the source length (`stacker::maybe_grow`), and the parse closure also checks and drops what it rejects there, because freeing a deeply nested tree recurses as deep as parsing it. [rust/crates/sqlty-python/src/parse.rs:109](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/parse.rs#L109)
- A `NewType` chain is dropped iteratively by a manual `Drop` impl, because the derived drop recurses once per link and overflows the stack on a long chain. [rust/crates/sqlty-python/src/types/ty.rs:253](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/types/ty.rs#L253)
- CTE ordering is a depth-first search without recursion, so a long chain of CTEs cannot overflow the stack. [rust/crates/sqlty-sql/src/analyzer/ctes.rs:177](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/src/analyzer/ctes.rs#L177)

## Consequences

A new recursive walk either goes through the red-zone guard or is iterative. A new thread pool sets its stack size above the red zone. Deeply nested inputs belong in the fuzz and scaling tests.
