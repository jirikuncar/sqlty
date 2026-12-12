# 0026. Pure Python package, native CLI in `sqlty-cli`

Status: Proposed (2026-12-12)

## Context

The `sqlty` wheel holds a pyo3 extension, `_core`, built once per CPython version and ABI: 36 release builds and 10 test builds per pull request. Only the analysis needs it; `SQL`, `Bound` and the drivers are pure Python. The native `sqlty` executable already runs every command without Python and ships on npm and Homebrew.

## Decisions

- `sqlty` is a `py3-none-any` wheel and requires `sqlty-cli` of the same version, a `py3-none-<platform>` wheel holding the native executable, as ruff, ty and uv ship theirs. One build per OS then serves every Python version, free-threaded included.
- `sqlty-cli` is a direct dependency, not an extra: `uvx sqlty` runs an executable of a dependency only with a warning, and `uv tool install sqlty` refuses one (uv 0.13.14). PEP 771 default extras, which would allow `sqlty[]`, is a Draft.
- The `sqlty` script lives in `sqlty` and runs the executable that `sqlty-cli` ships as package data, so the two wheels never write the same script and `uvx sqlty` and `uv tool install sqlty` work without a warning. The shim costs about 9 ms per run: `sqlty check` on 4 files took 41.4 ms against 49.8 ms for the wheel with `_core` and 32.5 ms for the executable alone.
- `sqlty.core` is removed; the CLI is the analysis API. The magic codec runs `sqlty rewrite -` once per declaring file.
- Rejected: building `_core` as `abi3` (3 builds per platform instead of 5, +0.15% instructions per query) keeps per-ABI builds and the extension; a polars-style pure package over an `abi3` `sqlty-core` keeps the same builds.

## Consequences

When the split ships, the maturin 1.15 floor and the `BaseException` catch in [0022](0022-packaging-release-and-python-api.md) no longer apply and are removed from it. Engine benchmarks and tests move from Python to Rust and the CLI.
