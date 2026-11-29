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

Tests go through the public API of the package they test: a Rust crate's from its
`tests/` against its `pub` items, sqlty's from `sqlty`, `sqlty.core`, the CLI or
`sqlty._core` (sqlty-ext's API), never a private `sqlty._*` module. Keep a test in `src/`
only for what no public call can observe, such as an allocation or a catalog-entry count.
`scripts/internal-tests.txt` counts what does not yet, per package (`#[test]`s in `src/`,
private uses in pytest files);
`tests/test_public_api_tests.py` fails when one rises and asks to lower it when one falls.

Tests run in parallel and in random order. A test must not depend on another
having run, nor on the working directory or global state another changes.
A test that measures wall time is marked `timing`.

A test that needs a package sqlty does not depend on imports it at the top, and
the package goes in a dependency group (`[dependency-groups]` in `pyproject.toml`),
which `uv sync --all-groups` and CI install. Don't use `pytest.importorskip`: a
missing package would skip the test silently, and `No-exec harness intact` fails on
any new skip. Skip only on what CI does not provide everywhere: a server
(`SQLTY_PG_DSN`), a package installed for one job (`--with pymysql`) or with no
wheel for every Python (`duckdb`).
