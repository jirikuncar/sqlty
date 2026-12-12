# 0016. Test harness design

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

The suites run under xdist, under coverage, in CI and nightly fuzzing, with Markdown tests shared between a Python and a Rust harness. Each of these can change what a test sees: generated inputs, plugin load order, parallel writers, line splitting.

## Decisions

- The default test run loads an explicit-examples-only Hypothesis profile, so coverage and suite time do not depend on generated inputs. The nightly Fuzz workflow generates with `--hypothesis-profile=fuzz`. [tests/conftest.py:15](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/conftest.py#L15)
- The mdtest plugin imports `sqlty` lazily from the runner, because coverage starts after `-p` plugins load and would otherwise miss the module-level lines of `sqlty`. [tests/_mdtest/plugin.py:21](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/_mdtest/plugin.py#L21)
- `--update-mdtest` disables pytest-xdist so one process writes each file, because parallel workers would each rewrite a file with only their own sections. [tests/_mdtest/plugin.py:36](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/_mdtest/plugin.py#L36)
- The mdtest parser splits Markdown on newline only, not `str.splitlines`, so its line numbers match the updater and the Rust mdtest harness. `splitlines` also breaks at form feeds and other separators a code block may hold. [tests/_mdtest/parser.py:184](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/_mdtest/parser.py#L184)
- The Rust mdtest harness splits files on `\n` only, not with `str::lines`, so CRLF line endings survive on lines it does not edit; written lines also take CRLF when the file uses it. [rust/mdtest/harness.rs:305](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/mdtest/harness.rs#L305)
- Property-test generators draw every choice from a byte string, so a failing case shrinks with its bytes: proptest drops and lowers bytes, and each draw falls back to its first choice once the bytes run out. [rust/fuzz/tests/properties/draw.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/fuzz/tests/properties/draw.rs#L1)
- Like Hypothesis, the property runner runs each distinct case once and rejects repeats as duplicates, while shrinking after a failure may revisit cases. `max_global_rejects` is set to 20 times the case count; otherwise a generator whose space is smaller than the requested cases would end the run on rejects. [rust/fuzz/tests/properties/draw.rs:115](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/fuzz/tests/properties/draw.rs#L115), [rust/fuzz/tests/properties/draw.rs:104](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/fuzz/tests/properties/draw.rs#L104)

## Consequences

The default run stays deterministic; generated inputs belong to the fuzz profile. Both mdtest harnesses count lines the same way, and an update leaves untouched lines byte for byte.
