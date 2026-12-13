# Command line

The commands and options are normative as generated into
[docs/reference/cli.md](../docs/reference/cli.md) from the clap definitions of
`sqlty-cli`; the requirements below say what the command line guarantees.

r[cli.one]
One CLI, `sqlty-cli`, MUST implement every command, and every distribution (PyPI, npm,
Homebrew, GitHub Releases) MUST ship the same native executable built from it, so each
prints the same output for the same input.
Verified by: rust/crates/sqlty-cli/tests/native.rs, tests/test_cli.py

r[cli.stdin]
`rewrite -` MUST read one source from standard input and write it, rewritten, to standard
output, changing no file. `--stdin-filename PATH` names the file it stands for (default
`stdin.py` in the current directory): that path selects the project configuration, its
schema and overrides, and an excluded path is written back unchanged. The output keeps the
input's byte order mark and line ending (`r[hosts.python.source.encoding]`). On any error,
input that is not UTF-8 included, the command MUST exit 2 and write nothing to standard
output. `--check` and `--diff` with `-`, and `--stdin-filename` or `--keep-lines` without
it, MUST exit 2.
Verified by: rust/crates/sqlty-cli/tests/cli.rs, rust/crates/sqlty-cli/tests/cli/rewrite-stdin.toml, rust/crates/sqlty-cli/tests/cli/rewrite-stdin-excluded.toml, rust/crates/sqlty-cli/tests/cli/rewrite-stdin-misuse-check.toml

r[cli.commands]
The commands are `rewrite`, `strip`, `format`, `check`, `complete`, `breaking`, `rule`,
`skill`, `server` and `version`. `rewrite`, `strip`, `format`, `check` and `complete` take
files or directories (default `.`) and the common options.
Verified by: rust/crates/sqlty-cli/tests/cli.rs, tests/test_docs.py

r[cli.check-preview]
`rewrite` and `strip` with `--check` or `--diff` MUST change no file and exit 1 when a file
would change.
Verified by: rust/crates/sqlty-cli/tests/cli.rs

r[cli.check-statistics]
`check --statistics` MUST count every query `check` reads in the checked Python files once:
each marked string, helper call and driver call, whatever rules are enabled; a driver call
on a helper's own query parameter is not one (`r[hosts.python.marker.drivers]`). Each counts
in exactly one of: typed, partially typed, without rows (a statement that returns none),
unparsed, or skipped by the rule that reports it (`fstring-skipped`, `tstring-skipped`,
`unchecked-query`, `dynamic-query`), so the counts add up to the total. A query with
variants counts once: unparsed if a variant is, else partially typed if a variant is, else
typed if a variant returns rows, else without rows; one past `max-query-variants` is
skipped. The line is
`Queries: N (T typed, P partially typed, W without rows, U unparsed, S skipped)`, followed by
` (rule: n, ...)` for the skipped ones by rule when S is not 0. As coverage.py reports
branches apart from statements, the variants are counted on a line of their own, printed
when a query has variants: `Variants: V in Q queries (T typed, P partially typed, W without
rows, U unparsed)`, each variant in exactly one bucket.
Verified by: rust/crates/sqlty-cli/tests/cli/statistics.md

r[cli.watch]
`check --watch` MUST re-check after a change to a checked file, schema, query file or
configuration, re-checking only modules the change can affect, with output identical to a
fresh `check`.
Verified by: rust/crates/sqlty-cli/tests/watch.rs

r[cli.complete]
`complete FILE:LINE:COL` MUST complete exactly where `check` checks a query, with the
file's own settings; a column is counted in characters, not bytes.
Verified by: tests/test_core_invariants.py::test_completion_finds_what_check_reads, tests/mdtest/completion/completion.md

r[cli.parallel]
`check` MUST use every available core, with no option to change it, and its output MUST
not depend on the number of cores.
Verified by: tests/test_threads.py::test_check_modules_reports_what_check_source_does

## Agent Skills

r[cli.skills]
`sqlty skill` MUST print the Agent Skills shipped in `skills/`, list them, and install them
into a directory.
Verified by: rust/crates/sqlty-cli/tests/cli/skill.md
