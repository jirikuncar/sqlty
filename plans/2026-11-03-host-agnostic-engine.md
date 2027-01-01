# A host-agnostic engine

> **Status:** stage 1 (no I/O in the engine crates) merged in
> [#862](https://github.com/jirikuncar/sqlty/pull/862). Stage 2 is done but for
> value sets; stage 5 needs a decision on the crate name.

Tracks [#856](https://github.com/jirikuncar/sqlty/issues/856), part of the epic
[#855](https://github.com/jirikuncar/sqlty/issues/855): make `sqlty-sql` an engine that a
TypeScript or Rust host can depend on, with no change to Python behavior.

## Stages

| Stage | Content | State |
|-------|---------|-------|
| 1 | Guard: no file, process or network access in `sqlty-sql` and `sqlty-python` | merged, [#862](https://github.com/jirikuncar/sqlty/pull/862) |
| 2 | Host-neutral type IR (SQL type, nullability, JSON shape, literal values); `SqlType::python` becomes the Python renderer | done: `Column::sql` and the driver definitions, but for value sets, which hosts read from the Python spelling |
| 3 | TypeScript and Rust renderers of the IR, with mdtest-style tables of every scalar | not started |
| 4 | Row-shape comparison in the engine: the host supplies declared fields, the engine reports `column-count-mismatch`, `nullable-mismatch` and the rest | not started |
| 5 | Stable, documented public API; publish to crates.io with an MSRV | needs a decision: crate name |

## Stage 1

- Schema files are read by the host (`src/sqlty/_config.py`), never by the engine:
  `load_schema_with_skipped` takes the SQL text. So the guard needs no exception for
  schema loading.
- `rust/crates/sqlty-sql/clippy.toml` lists the `std::fs`, `std::path::Path` metadata,
  `std::process`, `std::net` and standard stream calls as disallowed; `sqlty-python`
  links the same file. `cargo clippy --all-targets -D warnings` (prek and CI) fails on
  any use, however it is imported.
- The three unit tests that read files or run `cargo metadata` carry
  `#[expect(clippy::disallowed_methods, ...)]`. `expect` fails once the test stops
  needing it.
- `build.rs` reads the inference rules at compile time, never at run time, and says so
  with a crate-level `#![expect(clippy::disallowed_methods, ...)]`.
- `sqlty-lsp` and `sqlty-ext` talk to the editor and to Python, so they stay outside
  the guard.

## Stage 4

`check_source` (`src/sqlty/core.py`) compares inferred columns with the row type the extractor read
(TypedDict, dataclass, ...). The comparison is host-neutral once the host hands over
field names, types and optionality; the extraction stays in each host.

## Stage 5

The workspace is `publish = false`. Publishing needs a crate name (`sqlty-sql` or
`sqlty`), an API reviewed for semver, and owners on crates.io; decide with the
maintainer before opening it.
