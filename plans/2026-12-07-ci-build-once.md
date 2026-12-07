# Build each package once per CI run

Goal: in one Tests run, each artifact is compiled by one job and handed to the jobs that
use it as a workflow artifact, instead of every job restoring a Rust cache and building it
again. Jobs keep their `changes` conditions; a job whose consumers are all skipped is
skipped too.

## What builds what today (merge-queue run 47839919623)

| Artifact | Built by | Build time each |
|---|---|---|
| `sqlty._core`, debug, cp314 | Test 3.14, Docs, Fidelity, VS Code | 31-40 s (warm cache) |
| `sqlty._core`, debug, cp314t / abi3t | Threads 3.14t, Threads 3.15t | ~40 s (with tests) |
| `sqlty._core`, debug, abi3t | Test 3.15 builds the instrumented one only | in 188 s coverage step |
| `sqlty._core`, release | Bench | 106 s |
| wheel + sdist (maturin floor) | Package 3.14, 3.15 | 171 s |
| workspace, instrumented | Rust | 2m23-4m45 |
| workspace, stable test (doctests) | Rust doctests (#1954) | 2.4 min job |
| each published crate, verify | Rust packages | 2.5-4.5 min job |
| `sqlty-sql`/`sqlty-python` wasm32 debug | WebAssembly | 34 s |
| `sqlty-sql`/`-python`/`-lsp` wasip1 debug | WebAssembly | 34 s |
| `sqlty-wasm`, wasm profile | WebAssembly (`make playground`) | in 153 s |
| `libsqlty_ffi.a`, release | Go | in 147 s |

Each job also restores a multi-GB `rust/target` cache (10-20 s) to make its own build cheap.

## Proposal

1. `build-ext`: `maturin build` one debug cp314 wheel and `upload-artifact` it. Test 3.14,
   Docs, Fidelity and VS Code download and `uv pip install` it, and drop `setup`'s Rust
   toolchain and cache. The abi3t and cp314t builds have one consumer each (Test 3.15
   builds an instrumented one; Threads 3.14t, 3.15t), so they stay where they are.
2. Bench keeps its release build (one consumer). Package keeps its sdist-to-wheel build: it
   tests packaging itself.
3. WebAssembly: drop the wasm32-unknown-unknown debug check, which `make wasm` repeats for
   `sqlty-wasm` and all its engine crates; keep wasip1 (other target, other crate set).
4. Rust: doctests under `cargo llvm-cov` on the instrumented build in the Rust job, as a
   parallel step after the build, instead of a second (stable) workspace build.
5. Rust packages: `cargo package` verifies each crate in its own resolve (6 rebuilds of
   `sqlty-sql`); run it in the queue lane only, or `--no-verify` on PRs.
6. Only build jobs restore and (on main) save a Rust cache; consumers carry none.

## Effect (expected, to measure on the PR)

- Runner time: 3 fewer extension builds, 4 fewer cache restores, one fewer workspace build.
- Wall time: consumers start after `build-ext` (setup + ~35 s build + upload), so Python
  jobs start ~1 min later but skip their own 30-40 s build and cache restore; net +-30 s.
  The critical path stays the Rust and Go jobs.

## Risks

- One failed build fails every consumer at once (today each job fails on its own).
- Doctests on nightly under coverage could behave differently from stable.
