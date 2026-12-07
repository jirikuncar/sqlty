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

- Full-lane run 47935960996 (cold `coverage` cache), every job green: build 2m50, then
  the 11 crates at once in 66 s (the old job ran them in a row, ~5 min with reports);
  Python 3.15 coverage 3m39. CI wall 9.2 min against a queue-lane median of 6.5 min
  (12 runs, 12-06/07): the build and the artifact hop now precede the Python tests.
- Expected with main's cache: build ~1.5 min (90 s here with warm dependencies), so
  Python 3.15 ends near today's wall. To measure after merge.
- One artifact download took 2m47 (others 7-18 s).

## Not done

Docs, Fidelity and VS Code still build their own debug cp314 extension (one consumer per
lane outside the queue). Doctests and `cargo package` keep their own stable builds.

## Risks

- A failed build fails every consumer at once.
- The artifact is ~650 MB; upload and download add to the critical path.
- `sqlty-sql`'s scaling tests share the runner with the other crates' steps.
