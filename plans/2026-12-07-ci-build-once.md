# Build each package once per CI run

Goal: in one Tests run, the coverage gates compile the engine once and pass the build to
the jobs that test it, instead of each job restoring a Rust cache and building it again.
Every test step keeps its `changes` condition.

## Before

The Rust job built the workspace with coverage (2m23-4m45) and ran the crates in a row;
Test Python 3.15 built the extension with coverage again (`maturin develop`, ~30 s warm,
minutes cold), each job with its own `rust/target` cache.

## Design

- `Build with coverage` (the only Rust cache of the gates): `scripts/coverage.sh build`
  builds under `cargo llvm-cov show-env`, so both builds share `rust/target`:
  - the extension as an editable wheel (`maturin pep517 build-wheel --editable`);
  - every crate's tests as one nextest archive (`cargo nextest archive --workspace`).

  It uploads both as the `coverage-build` artifact; on `main` it only builds, for the cache.
- `Rust`: extracts the archive to `rust/target`, the path it was built at (`env!` paths such
  as `CARGO_BIN_EXE_sqlty` hold), then runs each affected crate as a parallel step. Each
  step has its own profile dir and nextest store, so the gates of `coverage-floors.txt`
  stay per crate.
- `Test Python 3.15`: installs the editable wheel, runs pytest and `sqlty-core`'s tests from
  the archive, then the Python and `sqlty-ext` gates.
- Test Python 3.14 (queue, nightly) is its own job and keeps its own build.

## Checks

- Locally: every crate's gate passes with the same uncovered-line counts as the floors;
  the 11 crates at once take 79 s on 4 cores against ~190 s (tests + reports) in a row.
- On the PR: CI wall time and the Rust, Python 3.15 and build job times against #1954.

## Not done

Docs, Fidelity and VS Code still build their own debug cp314 extension (one consumer per
lane outside the queue). Doctests and `cargo package` keep their own stable builds.

## Risks

- A failed build fails every consumer at once.
- The artifact is ~650 MB; upload and download add to the critical path.
- `sqlty-sql`'s scaling tests share the runner with the other crates' steps.
