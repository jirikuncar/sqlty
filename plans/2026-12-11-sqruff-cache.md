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

Bounded by count, as ty and rust-analyzer bound their parse caches: two generations of
2048 texts per linter; a hit moves into the current one, and a full current one replaces
the previous one (an approximate least-recently-used, no list to maintain). Texts are those
sqruff accepts (at most 4096 tokens). The linter is built on the first miss, so a fully
cached module never builds one.

Thread-local, no lock: the server checks a buffer on its one worker thread and wasm has one
thread; rayon workers of `sqlty check` each keep their own, bounded the same way.

## Prior art

| Tool | What it reuses | Key | Bound |
|------|----------------|-----|-------|
| ty (ruff `aa76787`, `ruff_db/src/parsed.rs:36`) | parsed module | file revision (salsa) | 200 entries, sieve eviction |
| rust-analyzer (`271bcc0`, `base-db/src/lib.rs:69`) | syntax trees | file text (salsa) | 128 entries, LRU; `lru.capacity` setting |
| ruff CLI (`aa76787`, `crates/ruff/src/cache.rs:73`, `:248`) | lint results per file, on disk | mtime, permissions, settings hash | entries unseen for 30 days dropped |
| ESLint `--cache` (`6577127`, `lib/cli-engine/lint-result-cache.js`) | lint results per file, on disk | metadata or content hash, config hash | none |
| sqruff LSP (`1ede0a2`, `crates/lsp/src/lib.rs:325`) | nothing | - | lints the whole document on each change |

Editors (ty, rust-analyzer) keep a fixed number of entries in memory; CLIs (ruff, ESLint)
persist per file across runs. This plan does the first; a persistent cache for `sqlty check`
is out of scope.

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
- A cache on disk for `sqlty check` across runs (ruff, ESLint `--cache`).
- The sqruff configuration (`LOADED`) is read once per process, so the server may not see
  an edited `.sqruff` until restart. Pre-existing; to verify and fix separately.

## Coordination

Thread "Add quick fixes for sqruff findings" (branch `feat/sqruff-fixes`) adds fix edits to
`Finding`; the cached value carries them in query offsets. Whichever lands second rebases.
