# 0022. Packaging, release and the Python API

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

SQLTy ships as wheels, npm packages, a Homebrew formula and a Go binary. Each registry and tool has rules that fail a release silently or loudly. The Python API is read by mypy and pyright, so its declarations follow what they infer, not what is newest.

## Decisions

- The CLI is published to npm as `@sqlty/cli`. The unscoped `sqlty` package is built alongside it to hold the name, because npm refuses the unscoped name as too close to `sqlite` until it grants an exception. [scripts/package_binaries.py:103](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/package_binaries.py#L103)
- The npm package's `repository.url` is written as `git+https://github.com/jirikuncar/sqlty.git`, the form npm normalizes to, because trusted publishing compares it with the repository and any other spelling fails publishing. [tests/test_packaging.py:251](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/test_packaging.py#L251)
- The wheel include path is relative to the project root, which needs maturin 1.12.1 or newer; older maturin globbed wheel includes relative to `python-source` and silently left the file out of the wheel. The abi3t wheel needs maturin 1.15. [tests/test_packaging.py:84](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/test_packaging.py#L84)
- `sqlty-vet` is plain Go and asks `sqlty service` of its own version over a pipe, because linking the engine through cgo needed a C toolchain, tied Linux builds to the runner's glibc, missed Windows and Alpine, and its static library (255 MB per platform) cannot ship in a Go module, so the golangci-lint plugin needed a checkout. esbuild's Go API runs its executable the same way and refuses another version. The Homebrew `sqlty-vet` formula depends on `sqlty`, and the Go action installs both. [go/engine/engine.go](https://github.com/jirikuncar/sqlty/blob/e849e25/go/engine/engine.go), [rust/crates/sqlty-cli/src/service.rs](https://github.com/jirikuncar/sqlty/blob/e849e25/rust/crates/sqlty-cli/src/service.rs)
- Release verification trusts the third-party tap when the installed Homebrew has a trust command, because recent Homebrew loads a third-party tap's formulae only once it is trusted. Older Homebrew lacks the command. [scripts/verify_release.py:144](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/verify_release.py#L144)
- `SQL` declares `R_co` and `P_contra` as explicit covariant and contravariant TypeVars rather than PEP 695 type parameters, because with inferred variance mypy and pyright infer them invariant. [src/sqlty/__init__.py:30](https://github.com/jirikuncar/sqlty/blob/92f4106/src/sqlty/__init__.py#L30)
- The CLI catches `BaseException` (except `KeyboardInterrupt` and `SystemExit`) to report internal errors, because a Rust panic surfaces through pyo3 as a `BaseException`, not an `Exception`. [src/sqlty/_cli.py:27](https://github.com/jirikuncar/sqlty/blob/92f4106/src/sqlty/_cli.py#L27)

## Consequences

`tests/test_packaging.py` guards the npm URL and the maturin minimum; keep its checks when changing the build. Moving to PEP 695 syntax needs mypy and pyright to infer the same variance.
