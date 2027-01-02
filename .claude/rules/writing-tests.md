---
paths:
  - "tests/**"
  - "rust/crates/*/tests/**"
  - "rust/crates/*/src/**"
  - "rust/fuzz/tests/**"
  - "benchmarks/test_*.py"
  - "pyproject.toml"
  - "scripts/internal-tests.txt"
---

# Writing tests

- Test through the public API: a crate from its `tests/` against `pub` items; SQLTy from
  `sqlty`, `sqlty.core`, the CLI or `sqlty._core`, never a private `sqlty._*` module.
- Keep a test in `src/` only for what no public call observes (an allocation, a
  catalog-entry count). `scripts/internal-tests.txt` counts the rest per package;
  `tests/test_public_api_tests.py` fails when a count rises.
- Use an mdtest for behavior; a unit test only for what an mdtest cannot express.
  Parametrize and reuse fixtures instead of copying setup.
- Coverage is 100%: Python `fail_under = 100`; Rust an empty
  `cargo llvm-cov report --show-missing-lines` list (nightly). Restructure a line no test
  runs: a `?` alone on a line or an unreachable `Err` arm counts as missed.
  `#[coverage(off)]` only on test modules and `Debug` impls.
- Tests run in parallel and random order: no dependence on another test, the working
  directory or shared global state.
- Never compare a time with a fixed limit: a slow runner breaks it, and it hides a slowdown
  below it. Measure two sizes in CPU time and bound the growth, as `tests/scaling.rs` of
  `sqlty-sql` and `tests/test_performance.py` do (`check-escapes` sees the direct forms). Run
  the test on slow code once to see it fail.
- Mark a Python test that measures time `timing`.
- Import an optional package inside the test that needs it, and add the package to a
  `[dependency-groups]` group. No `pytest.importorskip`.
- Skip only for what CI does not provide everywhere: a server (`SQLTY_PG_DSN`), a package
  installed for one job (`--with pymysql`), or one without a wheel for every Python
  (`duckdb`).
