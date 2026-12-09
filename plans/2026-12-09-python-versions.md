# Python spec at every supported version

Specifies `r[hosts.python.versions]` and `r[hosts.python.versions.suite]`, and closes
[D9 and D10](../spec/divergences.md). Today the Python mdtests run at 3.14 only; run at
each version on `main` they pass from 3.12 to 3.14, fail one section at 3.10 and 3.11
(`asynchat`, removed in 3.12, resolves there as it should) and 14 at 3.15 (closed parameter
`TypedDict`s, because the runner treats the version as explicit).

| Stage | What | Check |
|-------|------|-------|
| 1 | `rust/mdtest/python.rs` runs every section at each version from 3.10 to 3.15 as the environment's version, `requires-python` sections from their lower bound, `python-version` sections once; a failure names the version. Pin the `asynchat` section with `requires-python = ">=3.12"` and a sentence naming its table row. | the suite passes at all six. Done: one test runs the versions in turn and loads each section's schema once, 12.6 s against 3.7 s for 3.14 alone (debug, 4 cores) |
| 2 | D9: `Source::new` parses with `ParseOptions::with_target_version`; a module with an unsupported-syntax error is unparsed. One mdtest per syntax row, at the version before and the version that adds it. | `check_source` per file within noise of `main` (`bench-ci`) |
| 3 | D10: `scripts/generate_stdlib_types.py` reads typeshed's `sys.version_info` guards around classes; `stdlib_class` takes the version. `enum.StrEnum` at 3.10 and 3.11 in `resolution.md`. | `test_stdlib_table_matches_typeshed` |
| 4 | Runtime on 3.10 to 3.15 (Jiri, 2026-12-09): `requires-python = ">=3.10"`, `string.templatelib` and `SQLTemplate` imported only from 3.14, abi3 wheels from 3.10 plus the latest free-threaded one, the test matrix and the wheel import step on every version. | `tests/test_packaging.py::test_supported_pythons_agree` rewritten for 3.10 to 3.15; a wheel imports on each version |
