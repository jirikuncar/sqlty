# Performance

These objectives are blocking in work and review (AGENTS.md "Check budget"). How to
measure: [.claude/rules/performance.md](../.claude/rules/performance.md),
[benchmarks/README.md](../benchmarks/README.md),
[adr/0015](../adr/0015-performance-budgets-and-measurement.md).

r[perf.sql]
SQL type inference of one query (`analyze_select` plus `analyze_params`, run as one parse
in `analyze_query`, schema already loaded) MUST take under 100 µs, the time PostgreSQL
takes to type the same query over a Unix socket (Parse and Describe). The budget is for a
machine whose calibration loop takes 20 ms and scales with it; it holds for every query
kind `bench-ci` measures.
Verified by: benchmarks/bench_project.py

r[perf.python]
Python type inference (`check_source` minus the SQL time of its queries), averaged per
file, MUST be faster than `ruff check` on one thread on the same files.
Verified by: benchmarks/bench_project.py

r[perf.linear]
Time and memory MUST grow at most linearly with every input size: files, queries, tables,
columns, statements, nesting depth and line length. Scaling tests compare ratios: 8x the
input well under 64x the time; 1000 against 8000 files under 12x.
Verified by: tests/test_performance.py::test_wrapped_and_unwrapped_queries_scale_linearly, tests/test_performance.py::test_many_schema_or_query_files_scale_linearly, tests/test_performance.py::test_nested_expressions_scale_linearly, rust/crates/sqlty-sql/tests/scaling.rs

r[perf.sqruff]
With the `sqruff` rule on, sqlty MUST remember sqruff's findings for the query texts it
linted most recently, per sqruff configuration and dialect, and MUST NOT lint a remembered
text again: an edit to one query of a file in the server lints that query alone. Findings
MUST equal a fresh lint's, at the query's current position. A thread MUST remember at most
4096 query texts per sqruff configuration and dialect, none over 8 KiB, however many edits
were made.
Verified by: rust/crates/sqlty-format/tests/api.rs::an_edit_lints_only_the_query_it_changed, rust/crates/sqlty-format/tests/api.rs::a_remembered_query_reports_at_its_new_position, rust/crates/sqlty-format/tests/api.rs::a_placeholder_is_remembered_apart_from_text_of_the_same_length, rust/crates/sqlty-format/tests/api.rs::a_linter_forgets_a_query_after_4096_others, rust/crates/sqlty-format/tests/api.rs::a_query_over_8_kib_is_not_remembered

r[perf.completion]
Completion, hover and signature help per keystroke MUST NOT grow with the number of
tables; they are measured at 50, 540 and 5000 tables.
Verified by: benchmarks/test_benchmarks.py

r[perf.regressions]
A change on a check path MUST come with CPU and peak RSS measured against the merge base
on identical output (`make bench-ab`); a budget is raised only with a measurement, never
after a retry.
Verified by: benchmarks/ab.py

r[perf.memory]
Peak memory MUST stay linear in the project size: frozen maps as sorted slices, rare
fields behind a pointer, no copy of a schema or source per file
([adr/0007](../adr/0007-memory-footprint.md)).
Verified by: benchmarks/bench_project.py
