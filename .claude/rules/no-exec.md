---
paths:
  - "src/sqlty/**"
  - "tests/**"
  - "rust/crates/sqlty-sql/**"
  - "rust/crates/sqlty-python/**"
  - "rust/crates/sqlty-config/**"
---

# No-exec harness

The invariant is in [AGENTS.md](../../AGENTS.md#no-exec). These guards keep it:

| Guard | Where | Catches |
|-------|-------|---------|
| Static scan | `tests/test_no_exec.py` | A call in `src/sqlty` to `exec`, `eval`, `compile`, `__import__`, `importlib.import_module`, `get_type_hints`, `types.new_class` and the like, outside `tests/no_exec_allowlist.txt` |
| Audit hook | `tests/_no_exec.py`, loaded for every test | At runtime, any `exec`/`eval` or import that sqlty code runs, charged to the innermost `src/sqlty` function |
| No I/O in the engine | `rust/crates/sqlty-sql/clippy.toml` (`sqlty-python` and `sqlty-config` link it), run by `cargo clippy` | A file, process, network or standard stream call in `sqlty-sql`, `sqlty-python` or `sqlty-config`; a test or `build.rs` that needs one says so with `#[expect(clippy::disallowed_methods, ...)]` |

Audit hooks are not a sandbox: code can bypass them
([`sys.addaudithook`](https://docs.python.org/3/library/sys.html#sys.addaudithook)).
They catch mistakes; review catches intent.
