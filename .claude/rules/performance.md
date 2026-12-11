---
paths:
  - "rust/crates/**/*.rs"
  - "benchmarks/**"
  - "rust/crates/sqlty-bench/**"
---

# Performance

The budgets are in [AGENTS.md](../../AGENTS.md#check-budget).

## Why 100 µs

SQL inference must be faster than a round trip to the database, or asking the database
(as [sqlx](https://github.com/launchbadge/sqlx) does at compile time) would be the better
checker. The round trip is PostgreSQL typing the same query (Parse and Describe)
over a Unix socket: about 100 µs on a machine whose `bench_project.py` calibration loop
takes 20 ms. Real setups are slower: 126 µs (socket) and 211 µs (TCP) on a loaded laptop
([Cybertec](https://www.cybertec-postgresql.com/en/?p=4197)), 230-400 µs within one
cloud zone ([Bailis](https://bailis.org/blog/communication-costs-in-real-world-networks/)).

On shared CI runners a time varies up to 2x with the CPU type, even between two native
calls in one run, and a Python calibration loop does not follow it. So the check of one
query is budgeted in instructions: 900,000, the 100 µs at the 8.4 to 9.9 instructions
per ns `check_source` ran at on runners whose calibration loop takes 20 ms.

Python inference parses with ruff's parser and makes one pass over the module, as a
lint does, so `ruff check` on one thread is its bound.

## Measure, do not assume

- A new field on a per-item struct (query, column, node, file), an allocation, clone,
  `format!`, regex compile or lock on a check path can dominate the profile. Measure CPU
  and peak RSS against the merge base (`make bench-ab`, `make bench-rust`): release build,
  same machine, identical output. Inside noise is neutral, not a win.
- Do nothing for input that cannot report: gate on a cheap check, compute lazily
  (`LazyCell`, `OnceLock`), parse on lookup.
- Do work once at the widest scope that stays correct: schema, then file, then query.
  Key caches by value, not address (addresses are reused). An index rebuilt on unrelated
  changes can lose to the scan it replaced: measure mixed inputs, not only the case you
  optimized.
- Memory scales linearly too: borrow (`&str`, `Cow`, `Arc`) instead of copying a schema
  or source per file. A cloned `Regex` starts with an empty cache; share it through `Arc`.
- Parallel work reports CPU next to wall time. Parsing workers use 32 MiB stacks; never
  hold a lock or sit in a `LazyLock` init while waiting on the pool; a forked child runs
  serially.

## Linear scaling

Cost grows at most linearly with input size: files, queries, tables, columns, statements,
nesting and line length. No `Vec::contains` dedupe, no clone of a table per statement,
no rescan of the source per query, no `Vec` of `(reference, column, ..)` searched by key,
no loop over every pair of a list; use a `HashSet` or map, mutate in place, index once.
Prove it by doubling the input up to 32x; time hides a quadratic term below ~1000 parts,
so count instructions (`scaling_queries` in `benchmarks/bench_project.py`, run by
`bench-ci`).
