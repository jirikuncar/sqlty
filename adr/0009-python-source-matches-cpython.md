# 0009. Python source handling matches CPython

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

sqlty reads and edits Python in Rust for speed, but the reference is CPython: `ast.parse`, `repr` and the tokenizer. A difference in reading moves a query or a line; a difference in printing breaks a signature. Edits must leave line numbers and every string intact.

## Decisions

- The Rust parser is wrapped so that it answers only where it provably reads source as `ast.parse` does. A byte order mark, NUL, surrogate escapes, unknown or grammar-changing `__future__` imports, CPython tokenizer limits and nesting deeper than `MAX_DEPTH` return `None`, so the caller treats the source as unparsed; a module is then checked from its strings alone. A source longer than `MAX_LEN` is unparsed too, because the parser recurses once per nesting level and could overflow. [rust/crates/sqlty-python/src/parse.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/parse.rs#L1)
- The tokenizer resets bracket depth at any line that can only start a statement, so a lexing gap cannot shift the depth for the rest of the file. [rust/crates/sqlty-python/src/tokens.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/tokens.rs#L1)
- `repr_float` first takes Rust's shortest round-trip digits, then re-rounds the exact value to that many digits and uses it when it reads back. Of two equally near shortest spellings Python's `repr` picks the even one, while Rust's `{:e}` rounds up. [rust/crates/sqlty-python/src/unparse.rs:951](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/unparse.rs#L951)
- The rewriter only adds or removes the `SQL[T]()` wrapper and never modifies string content, which guarantees `strip(rewrite(x)) == x`. [rust/crates/sqlty-python/src/rewriter.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/rewriter.rs#L1)
- Imports are added inline (appended with `; `) instead of on a new line, so line numbers stay the same. CPython decodes a script from the end of its coding line and drops the first decoded line, so imports never go on a line of their own above the first statement. [rust/crates/sqlty-python/src/rewriter.rs:1055](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/rewriter.rs#L1055)
- Suppression comments cover lines counted at `\n` only, never at a lone `\r`, because diagnostics, the CLI and the language server all end lines at `\n`. Counting `\r` as a line break would put suppressions on different lines than the diagnostics they target. [rust/crates/sqlty-python/src/suppress.rs:478](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/suppress.rs#L478)
- `only_imported` treats a helper name as imported-only when its line matches a strict `from x import names` or `import names` pattern with nothing but names after it. `from run(...)` can continue a `yield` or `raise` over two lines and a string can continue with a call, so a looser pattern would hide real calls. [rust/crates/sqlty-python/src/calls.rs:704](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/calls.rs#L704)
- Resolving a union resolves every member before combining them, rather than stopping at the first unresolvable one, because each resolution may fill a cache of the `Names` provider that later lookups rely on. [rust/crates/sqlty-python/src/types/resolve.rs:312](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/types/resolve.rs#L312)

## Consequences

Where the Rust side cannot prove it agrees with CPython it returns `None` and the caller treats the source as unparsed. The differential fuzzers compare against CPython; a new construct is added to them. Rewrites never change a line count or a string's content.
