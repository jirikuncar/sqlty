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
output, changing no file. `--stdin-filename PATH` names the file it stands for: that path
selects the language, the project configuration and its overrides. On any error the
command MUST exit 2 and write nothing to standard output.
Verified by: rust/crates/sqlty-cli/tests/cli.rs
Status: planned (plans/2026-12-12-pure-python-package.md)

r[cli.commands]
The commands are `rewrite`, `strip`, `format`, `check`, `complete`, `breaking`, `rule`,
`skill`, `server` and `version`. `rewrite`, `strip`, `format`, `check` and `complete` take
files or directories (default `.`) and the common options.
Verified by: rust/crates/sqlty-cli/tests/cli.rs, tests/test_docs.py

r[cli.check-preview]
`rewrite` and `strip` with `--check` or `--diff` MUST change no file and exit 1 when a file
would change.
Verified by: rust/crates/sqlty-cli/tests/cli.rs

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
