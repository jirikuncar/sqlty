# 0015. Performance budgets and measurement

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

SQLTy runs on every keystroke and in CI, so speed is a feature with a budget (`spec/perf.md`). CI runners are shared and noisy. A budget that flakes is ignored, and one that is too loose hides regressions, so the measurement method is part of the decision.

## Decisions

- A one-query check must beat the database round trip that types the same query: PostgreSQL Parse and Describe over a Unix socket, about 100 us on a machine whose calibration loop takes 20 ms (`spec/perf.md`). Slower runners get a proportionally larger budget. [benchmarks/bench_project.py:60](https://github.com/jirikuncar/sqlty/blob/92f4106/benchmarks/bench_project.py#L60)
- Scenario benchmarks run three times each, because the runs are short. An over-budget benchmark is measured again, up to three attempts, before failing, because another job on a shared runner can slow a single run. [benchmarks/bench_project.py:55](https://github.com/jirikuncar/sqlty/blob/92f4106/benchmarks/bench_project.py#L55), [benchmarks/bench_project.py:487](https://github.com/jirikuncar/sqlty/blob/92f4106/benchmarks/bench_project.py#L487)
- Times of 5 ms or less are reported but not budgeted, because on a shared CI runner they are noise. LSP benchmarks send enough requests (100 hovers at about 0.5 ms each) that the total stays above that floor. [benchmarks/bench_project.py:57](https://github.com/jirikuncar/sqlty/blob/92f4106/benchmarks/bench_project.py#L57), [benchmarks/lsp.py:30](https://github.com/jirikuncar/sqlty/blob/92f4106/benchmarks/lsp.py#L30)
- Per-kind microsecond timings are too noisy to budget one by one, so only the sum per analysis function (`analyze_select`, `analyze_params`, `analyze_query`) is budgeted. [benchmarks/bench_project.py:388](https://github.com/jirikuncar/sqlty/blob/92f4106/benchmarks/bench_project.py#L388)
- Completion per keystroke must not grow with the schema, so each completion benchmark runs at 50, 540 and 5000 tables and CodSpeed shows a regression and the sizes side by side. [benchmarks/test_benchmarks.py:77](https://github.com/jirikuncar/sqlty/blob/92f4106/benchmarks/test_benchmarks.py#L77)
- Scaling tests multiply the input by 8 and require well under the 64x a quadratic algorithm would cost (24x the small run for queries), so a per-string scan of the calls is caught without flaky timing. [tests/test_performance.py:44](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/test_performance.py#L44)
- Schema and query file scaling is checked at 1000 versus 8000 files, requiring under 12x, well below the 64x of a pairwise comparison of paths. [tests/test_performance.py:98](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/test_performance.py#L98)
- The Rust scaling tests measure the CPU time of the current thread instead of wall time. In wall time a neighbouring process holding the core stretches a long run more than a short one, which often ends within its time slice, skewing the ratio. Work handed to other threads is not counted, because the analyzer calls run on the caller thread. [rust/crates/sqlty-sql/tests/scaling.rs:21](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-sql/tests/scaling.rs#L21)
- Benchmark corpus repositories are cloned with `GIT_LFS_SKIP_SMUDGE=1`, because Git LFS objects (liberapay's fonts) need credentials and are not code. [benchmarks/corpus.py:68](https://github.com/jirikuncar/sqlty/blob/92f4106/benchmarks/corpus.py#L68)
- `sqlty.__version__` is resolved lazily in module `__getattr__`, because importing `importlib.metadata` costs about 10 ms at import time. [src/sqlty/__init__.py:15](https://github.com/jirikuncar/sqlty/blob/92f4106/src/sqlty/__init__.py#L15)
- Language server requests are budgeted by the server's CPU time (all its threads, from Linux `schedstat`), not the round trip, which also counts the client's JSON parsing and thread wake-ups that differ between runners. [benchmarks/bench_project.py:384](https://github.com/jirikuncar/sqlty/blob/ef36406/benchmarks/bench_project.py#L384)
- Real setups are slower than the 100 µs budget: 126 µs (socket) and 211 µs (TCP) on a loaded laptop ([Cybertec](https://www.cybertec-postgresql.com/en/?p=4197)), 230-400 µs within one cloud zone ([Bailis](https://bailis.org/blog/communication-costs-in-real-world-networks/)). If SQLTy were slower, asking the database (as [sqlx](https://github.com/launchbadge/sqlx) does at compile time) would be the better checker.
- On shared CI runners a time varies up to 2x with the CPU type, even between two native calls in one run, and a Python calibration loop does not follow it. So the check of one query is budgeted in instructions: 900,000, the 100 µs at the 8.4 to 9.9 instructions per ns `check_source` ran at on runners whose calibration loop takes 20 ms.
- Python inference parses with ruff's parser and makes one pass over the module, as a lint does, so single-threaded `ruff check` is its bound.

## Consequences

A change that touches a hot path runs the benchmarks and stays within budget. New scaling tests compare ratios, not absolute times. Raising a budget needs a measurement, not a retry.
