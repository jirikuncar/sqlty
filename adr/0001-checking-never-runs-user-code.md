# 0001. Checking never runs user code

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

sqlty checks code it does not trust: pull requests, freshly cloned repositories, query text from CI logs. Importing a module or running a project's interpreter would run that code with the user's rights. Static reading is weaker than importing, so every gap has to fail safe.

## Decisions

- Row types and helper modules are read from source and never imported, executed or evaluated, so checking cannot run user code. Unknown names yield unknown types, and a field of unknown type is never reported. [rust/crates/sqlty-python/src/types/mod.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/types/mod.rs#L1), [rust/crates/sqlty-python/src/index.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/index.rs#L1)
- `psycopg.sql` compositions are evaluated on a model of the psycopg classes, `str.format` and `str.join`, never by running user code. Where the model falls short, evaluation stops and the module is left to Python. [rust/crates/sqlty-python/src/compose.rs:1](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-python/src/compose.rs#L1)
- When sqlty finds a `.venv` in the checkout rather than an activated environment, it reads the Python version from config and `site-packages` but never runs that interpreter, because a `.venv` comes with the checkout and is untrusted. [rust/crates/sqlty-cli/src/native.rs:61](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-cli/src/native.rs#L61)
- Tests fail when sqlty executes, evaluates or imports what a source names. A PEP 578 audit hook charges each exec, eval or import to the innermost function of `src/sqlty`. Import statements and module bodies are free; other functions need an entry in `tests/no_exec_allowlist.txt`. Libraries that evaluate on sqlty's behalf are outside the hook's sight, so a static scan finds those calls. Audit hooks are no sandbox: this catches mistakes and review catches the rest. [tests/_no_exec.py:1](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/_no_exec.py#L1)
- CI runs `check_no_exec_harness.py` from the base branch (AGENTS.md#no-exec), so a branch cannot edit the rules it is held to. Against the merge base the guard files stay unchanged, the allowlist only shrinks, no mdtest assertion is lost and no skip, xfail or test removal is added. [scripts/check_no_exec_harness.py:1](https://github.com/jirikuncar/sqlty/blob/92f4106/scripts/check_no_exec_harness.py#L1)
- The `import_module` case of the no-exec guard runs only on Python 3.15 and later, because `importlib.import_module` raises the import audit event only from 3.15. [tests/test_no_exec.py:44](https://github.com/jirikuncar/sqlty/blob/92f4106/tests/test_no_exec.py#L44)
- `sqlty-vet` collapses each finding to one output line, because query text is untrusted and a newline followed by a workflow command could be run by GitHub Actions. [go/analyzer/analyzer.go:112](https://github.com/jirikuncar/sqlty/blob/92f4106/go/analyzer/analyzer.go#L112)

## Consequences

A new feature that needs a value from user code models it statically or reports an unknown type. It never imports. The allowlist in `tests/no_exec_allowlist.txt` only shrinks. Output that carries user text stays on one line wherever a CI system parses it.
