# Core

## Purpose

r[core.purpose]
sqlty MUST infer the result and parameter types of SQL written as strings in host source
code (Python, Go, TypeScript and JavaScript) and in `.sql` files, from a schema read as
text, without connecting to a database, and MUST report where the host code's declared
types, names or calls disagree with the query.
Verified by: tests/mdtest/check/type_annotation.md, tests/mdtest/type_inference/contract.md

r[core.engine]
Every analysis MUST run in one Rust engine (`rust/crates/sqlty-sql` for SQL,
`rust/crates/sqlty-python` for Python source), which every surface calls; no surface may
carry a second implementation of an analysis ([adr/0024](../adr/0024-host-code-stays-minimal.md)).
Verified by: tests/hosts.test.mjs, tests/test_threads.py::test_check_modules_reports_what_check_source_does
Status: divergent (D3)

r[core.engine.no-io]
`sqlty-sql` and `sqlty-python` MUST NOT perform I/O; files, environments and clocks reach
them through host traits; `cargo clippy` rejects a file, process, network or standard
stream call there (`disallowed-methods`).
Verified by: rust/crates/sqlty-sql/clippy.toml

## Inputs

r[core.inputs]
The inputs of an analysis are: host source text, a schema (DDL as text, zero or more
files), `.sql` query files, settings (see [config.md](config.md)) and, for the
Python host, the source of modules it imports. The result MUST depend on nothing else: not
on the network, the clock, environment variables other than those the CLI documents, or a
database.
Status: planned (a test that varies the clock and the environment; only thread order is tested, by tests/test_threads.py)

r[core.inputs.unknown]
What sqlty cannot resolve statically MUST be unknown, never guessed: an unknown type
admits any declared type, and a field of unknown type is never reported.
Verified by: tests/mdtest/type_inference/unknown_types.md, tests/mdtest/types/resolution.md

## Invariants

r[core.no-exec]
Checking MUST NOT import, execute or evaluate anything a checked file names, nor run the
interpreter of a checked project's `.venv` ([adr/0001](../adr/0001-checking-never-runs-user-code.md)).
`tests/no_exec_allowlist.txt` MUST stay empty.
Verified by: tests/test_no_exec.py::test_no_new_call_executes_code, tests/test_no_exec.py::test_guard_catches

r[core.sql-is-str]
`SQL[R, P]` MUST be a `str` subclass that works wherever a string works, at run time and
for type checkers.
Verified by: tests/test_typecheckers.py, tests/mdtest/rewrite/contract.md

r[core.determinism]
Output MUST NOT depend on hash or set order, thread count, the order modules are checked
in, or which thread fills a cache first ([adr/0008](../adr/0008-threads-locks-and-shared-caches.md)).
Verified by: tests/test_threads.py::test_cold_schema_cache_misses_race_to_the_same_answers, tests/test_threads.py::test_check_modules_reports_what_check_source_does

r[core.hostile-input]
Any input, including unparsable, partial, deeply nested, huge, non-UTF-8 or adversarial
source and schemas, MUST terminate in time and memory linear in its size and MUST NOT
crash the process. Past a documented limit the result is unknown or skipped, never an
error ([adr/0003](../adr/0003-bounded-analysis-of-hostile-input.md),
[adr/0004](../adr/0004-stack-depth-and-segments.md)).
Verified by: tests/test_threads.py::test_expressions_nested_too_deep_are_not_analyzed, tests/test_threads.py::test_long_chains_of_set_operations_are_not_analyzed, rust/crates/sqlty-sql/tests/scaling.rs

r[core.panics]
The engine MUST NOT panic on any input. A panic that happens anyway MUST surface as an
`internal-error` diagnostic for the file in `check`, as a crash report with a prefilled
issue link in the CLI, and as `internal-error` with a restarted engine in WebAssembly hosts.
Verified by: rust/crates/sqlty-wasm/tests/failures.rs, rust/crates/sqlty-cli/tests/host.rs::a_panic_prints_a_bug_report_link_and_a_healthy_run_does_not, tests/playground.test.mjs

r[core.threat-model]
Trust boundaries are those of [THREAT_MODEL.md](../THREAT_MODEL.md); a change MUST keep
them.
Verified by: tests/test_no_exec.py::test_no_new_call_executes_code

## Platform

r[core.platform.python]
The Python package MUST install, import and be tested on every CPython from 3.12 to 3.15
([adr/0025](../adr/0025-python-3-12-and-newer.md)),
the latest free-threaded build included, and checked sources MAY target any of them
([`python-version`](../docs/reference/configuration.md#python-version)). What only a newer
Python offers is a row of the `r[hosts.python.versions]` table. The engine reaches Python
only as the native executable (`r[hosts.python.package.cli]`), so no part of the Python
package depends on the interpreter's version or ABI.
Verified by: tests/test_packaging.py::test_supported_pythons_agree
Status: planned (plans/2026-12-12-pure-python-package.md)
