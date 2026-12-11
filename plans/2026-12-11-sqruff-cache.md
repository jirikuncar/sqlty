# Lint only changed queries with sqruff

Requirement: `r[perf.sqruff]`. Keeps `r[perf.linear]`, `r[perf.memory]`,
`r[editor.lsp.features]`, `r[editor.lsp.stale]` and adr/0008 true.

## Problem

`lint_source` runs sqruff on every query of a module each time the module is checked. In
the server, one edit to a 100-query file takes 208 ms with `sqruff = "warn"` and 13 ms
without; 781 ms against 49 ms at 400 queries (main 67845c1, release build, median of 10
edits).

## Change

The thread-local `LINTERS` entry of each linter (dialect, mode, configured project) also
holds that linter's results by query text, as it was before placeholders are masked, so
the placeholder filter is part of the result. A result is what `lint_with` keeps for the
query: rule code, sqruff's message without the origin suffix, span and fix edits, all in
query offsets. After the lookup, spans move to source offsets and the origin is appended,
so a query that only moved, or sits twice in a file, reports at its own position. A panic
inside sqruff is cached as no findings, as it is reported today.

Two generations per linter: a hit is moved into the current one; when the current one
passes 4 MiB of keys and results it replaces the previous one. A query whose text is over
64 KiB is linted every time, not kept. The linter is built on the first miss, so a fully
cached module never builds one.

Thread-local, no lock: the server checks a buffer on its one worker thread and wasm has one
thread; rayon workers of `sqlty check` each keep their own, bounded the same way.

## Hosts

Every host lints through `sqlty_format::pipeline::check_module`: CLI, `sqlty server`,
Python extension, WebAssembly (playground, VS Code web). All gain the cache; none changes
its code.

## Tests

`rust/crates/sqlty-format/tests/` through `lint_source`:

- Equality: a module linted, then with one query moved, one duplicated, and a placeholder
  `%s` next to the literal `pp` (same masked text), reports what a fresh process does,
  each at its own position.
- Speed (`timing`, thread CPU time as `sqlty-sql/tests/scaling.rs`): with the linter warm,
  lint 200 distinct queries, change one, and the second lint takes under a tenth of the
  first (expected about 1/200).

## Budget

- Edit in the server, 100 queries, sqruff on: about 15 ms, the cost with the rule off plus
  one query's lint.
- `sqlty check`: one hash lookup per query; must stay within noise of main
  (`make bench-ab`, CPU and RSS, sqruff on and off).

## Out of scope

- `sqlty format` and the format code action (layout rules per request, not per keystroke).
- The sqruff configuration (`LOADED`) is read once per process, so the server may not see
  an edited `.sqruff` until restart. Pre-existing; to verify and fix separately.

## Coordination

Thread "Add quick fixes for sqruff findings" (branch `feat/sqruff-fixes`) adds fix edits to
`Finding`; the cached value carries them in query offsets. Whichever lands second rebases.
