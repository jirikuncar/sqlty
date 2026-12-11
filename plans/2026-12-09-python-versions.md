# Python spec at every supported version

Specifies `r[hosts.python.versions]` and `r[hosts.python.versions.suite]` for CPython 3.12
to 3.15 ([adr/0025](../adr/0025-python-3-12-and-newer.md)), and closes
[D9 and D10](../spec/divergences.md). Today the Python mdtests run at 3.14 only.

| Stage | What | Check |
|-------|------|-------|
| 1 | `rust/mdtest/python.rs` runs every section at each version from 3.12 to 3.15 as the environment's version, and a section that sets `python-version` or `requires-python` once, at that version; a failure names the version. Standard-library removals are tested at pinned versions on each side. | the suite passes at all four. Done: one test runs the versions in turn and loads each section's schema once, 12.6 s against 3.7 s for 3.14 alone at six versions (debug, 4 cores) |
| 2 | D9: `Source::new` parses with `ParseOptions::with_target_version`; a module with an unsupported-syntax error is unparsed. One mdtest per syntax row, at the version before and the version that adds it. | `check_source` per file within noise of `main` (`bench-ci`). Done (`py/parse-at-version`): bench-ab against stage 4, CPU +4.1% at x1 and -1.4% at x4, output identical |
| 3 | D10: `scripts/generate_stdlib_types.py` reads typeshed's `sys.version_info` guards around classes; `stdlib_class` takes the version. `warnings.deprecated` at 3.12 and 3.13 in `resolution.md`. | `test_stdlib_table_matches_typeshed`. Done (`py/stdlib-versions`): bench-ab against stage 2, CPU +1.3% at x1 and +1.0% at x4, output identical |
| 4 | `python-version` and `--python-version` take 3.12 to 3.15, a lower `requires-python` bound reads as 3.12; `requires-python = ">=3.12"`, `string.templatelib` and `SQLTemplate` imported only from 3.14, wheels and the test matrix on every version. | `tests/test_packaging.py::test_supported_pythons_agree` for 3.12 to 3.15; a wheel imports on each version. Done (`py/python-312`) |
