# Pure Python package, native CLI in `sqlty-cli`

Decision: [adr/0026](../adr/0026-pure-python-package.md). Specifies `r[hosts.python.package.pure]`, `r[hosts.python.package.cli]`, `r[cli.stdin]` and
the changed `r[core.platform.python]`, `r[cli.one]`, `r[hosts.python.codec]`,
`r[hosts.python.api]` and `r[hosts.parity]`. Goal: the Python test matrix (3.12 to 3.15,
free-threaded included) installs one prebuilt `sqlty-cli` per OS instead of building
`_core` once per interpreter.

| Package | Wheel | Holds |
|---------|-------|-------|
| `sqlty` | `py3-none-any` | `SQL`, `Bound`, `NoParams`, `SQLTemplate`, `row_form`, `JSON`, `sqlty.drivers.*`, `sqlty.magic`, the `sqlty` script (shim), `sqlty_magic.pth`, skills |
| `sqlty-cli` | `py3-none-<platform>`, maturin `bindings = "bin"` | `sqlty_cli/__init__.py` (`binary()`), `sqlty_cli/bin/sqlty[.exe]` |

```console
pip install sqlty                  # both wheels; `sqlty check .` runs the binary
uvx sqlty check .                  # unchanged, no warning
uv tool install sqlty              # works
pip install --no-deps sqlty        # runtime only, about 100 KB
```

| Stage | What | Check |
|-------|------|-------|
| 1 | `rewrite -` with `--stdin-filename` (`r[cli.stdin]`) | trycmd cases in `rust/crates/sqlty-cli/tests/cli.rs`: rewritten stdout, config of the named path, exit 2 with empty stdout on error |
| 2 | `sqlty-cli` wheel: `pyproject.toml` beside the crate, binary as `sqlty_cli` package data, `binary()` | wheel tag `py3-none-<platform>`; `binary()` runs `version` |
| 3 | `sqlty` shim script: `os.execv` on POSIX, `subprocess` + exit code on Windows, `--python sys.executable`; exit 2 naming `sqlty-cli` when missing | `tests/test_packaging.py`: `pip`, `uvx`, `uv tool install` each run `sqlty version`; `--no-deps` install imports `sqlty` and the drivers |
| 4 | Magic codec through stage 1 | `tests/mdtest/codec/basic_codec.md` unchanged; files without the declaration start no process |
| 5 | Port the engine tests that use `sqlty.core`, `_core` or `_cli` in-process (about 506 functions) to cargo tests, trycmd or `sqlty` subprocess runs; the no-exec harness count must not drop | harness count, coverage gates |
| 6 | Delete `sqlty.core`, `_core.pyi`, `_helpers.py`, `_source.py`, `_lint.py`, `rust/crates/sqlty-ext`, the pygments entry point and `src/sqlty/lexer.py` (moved to a docs-only lexer, open question 1); docs `python-api.md` loses the `sqlty.core` section | `tests/test_docs.py`, `test_public_api_tests.py` |
| 7 | CI: Python jobs install the Linux `sqlty-cli` wheel built once per run; release builds `sqlty-cli` wheels from the 6 binaries it already builds for npm and Homebrew, plus one pure `sqlty` wheel and sdist | `tests.yml` and `pypi.yml` runs green; release dry run on a branch with Jiri's ok |
| 8 | Docs: installation, magic-codec guide (one process per codec file), release notes (`sqlty.core` removed) | docs build |

## Hosts

Only the Python distribution changes. CLI, `sqlty server`, wasm (playground, VS Code web,
ESLint) and `sqlty-vet` keep their code; the PyPI CLI becomes the same binary as npm and
Homebrew, so `r[cli.one]` holds by construction.

## Budget

- Per-query SQL time and Python inference are engine code and do not change.
  `benchmarks/bench_project.py` measures them through `sqlty.core` today; stage 5 moves
  `micro` and `python_us` to a Rust bench (`rust/crates/sqlty-bench`) over the same synthetic
  files before stage 6 deletes `sqlty.core`, and `bench-ci` keeps failing on the same budgets.
- Measured on main 7c23825, `sqlty check .`: wheel today 49.8 ms (4 files) and 67.4 ms
  (300 files); shim then binary 41.4 and 60.3 ms; binary alone 32.5 and 51.7 ms.
- Codec: one process per `# coding: sqlty` file, about 16 ms (binary start plus rewrite).

## Out of scope

- Default extras (PEP 771, Draft) to make `sqlty[]` the runtime-only install.
- Publishing `sqlty-cli` for more targets than the 6 the release builds today.

## Risks

- The binary under `site-packages` must find the project venv: the shim passes
  `--python`; a user running `sqlty_cli/bin/sqlty` directly falls back to discovery.
- Windows has no `exec`: the shim waits on a child process and forwards its exit code and
  Ctrl+C.
- The pre-commit hooks (`language: python`) install `sqlty` and so `sqlty-cli`: no change.
- Removing `sqlty.core` breaks any outside user of it; it is documented today.

## Open questions

1. Docs highlighting (`zensical.toml` `extend_pygments_lang`): decided 2026-12-12, a
   docs-only pygments lexer in the repo (no PyPI package) asks the binary. It starts one
   `sqlty server` for the build and requests the semantic tokens of each code block
   (`r[editor.lsp.tokens]`, branch `feat/highlight-checked-strings`); until that lands, a
   hidden `sqlty highlight -` command reading stdin. Either way one engine answers, as the
   editor and playground do.
2. Is the `sqlty-cli` pin exact (`==`), as polars pins `polars-runtime-32`? Recommended: yes.
