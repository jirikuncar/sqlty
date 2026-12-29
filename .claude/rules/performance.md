---
paths:
  - "rust/crates/**/*.rs"
  - "benchmarks/**"
  - "rust/crates/sqlty-bench/**"
---

# Performance

Budgets: [spec/perf.md](../../spec/perf.md). Rationale: [adr/0015](../../adr/0015-performance-budgets-and-measurement.md).

## Measure

- Measure a new per-item field (query, column, node, file), allocation, clone, `format!`,
  regex compile or lock on a check path: CPU and peak RSS against the merge base
  (`make bench-ab`, `make bench-rust`), release build, same machine, identical output.
  Inside noise is neutral, not a win.
- Measure mixed inputs, not only the case you optimized: an index rebuilt on unrelated
  changes can lose to the scan it replaced.
- Report CPU next to wall time for parallel work.

## Do less

- Skip input that cannot report: gate on a cheap check, compute lazily (`LazyCell`,
  `OnceLock`), parse on lookup.
- Do work once at the widest correct scope: schema, then file, then query.
- Key caches by value, not address.
- Borrow (`&str`, `Cow`, `Arc`) instead of copying a schema or source per file; no `clone`
  where a borrow works. Share a `Regex` through `Arc`: a clone starts with an empty cache.
- A regex in the source is a `sqlty_sql::pattern!`, which builds an automaton for ASCII text
  with the crate. Use `Pattern::new` when nearly every text matches and its groups are read,
  or for `\p{..}`. A fixed prefix or word needs no regex.
- No allocation in hot lookups.

## Threads

- Parser workers use 32 MiB stacks.
- Never hold a lock or sit in a `LazyLock` init while waiting on the pool.
- A forked child runs serially.

## Linear scaling

- No `Vec::contains` dedupe, clone of a table per statement, rescan of the source per
  query, `Vec` of `(reference, column, ..)` searched by key, or loop over every pair: use a
  set or map, mutate in place, index once.
- Prove it by doubling the input up to 32x; each doubling may at most double the cost.
  Below ~1000 parts time hides a quadratic term, so count instructions.
- A shape that was quadratic gets a row in `scaling_queries` of
  `benchmarks/bench_project.py`, which `bench-ci` runs.
