# Command line

The commands and options are normative as generated into
[docs/reference/cli.md](../docs/reference/cli.md) from the clap definitions of
`sqlty-cli`; the requirements below say what the command line guarantees.

r[cli.one]
One CLI, `sqlty-cli`, MUST implement every command; the Python package's `sqlty` and the
native executable (npm, Homebrew, GitHub Releases) MUST run the same code and print the
same output for the same input.
Verified by: rust/crates/sqlty-cli/tests/native.rs, tests/test_cli.py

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

r[cli.check-named-files]
`check` of a file named on the command line MUST also read the project modules it imports,
transitively: `import a.b`, `from a import b` and relative imports, each resolved against
the directory of the importer's configuration and of each configuration holding it (or the
current directory without one), their `src` and parent, and the importer's package root. A module so reached MUST NOT be reported, fixed or
counted by `--statistics`; it is read only for what it defines (helpers, row types,
fragments, driver aliases), as a checked module of [hosts/python.md](hosts/python.md), with
the module names a check of that directory gives it. A
module the walk of its project leaves out (`r[config.files.selection]`), or one outside
every such directory (an installed package), is not read. For a named file, `check` MUST
then report what `check` of its project's directory reports for that file, except
`redundant-optional` (`r[cli.check-named-files.redundant-optional]`) and an import that
only binds through the bare stem a project check also gives a module of a folder without
`__init__.py` outside those roots: as in mypy and ty, a named file looks for a module
only under its search roots. Import cycles end;
each module is read once, so the cost is linear in the modules reached, not in the project.
Verified by: rust/crates/sqlty-cli/tests/cli/named-files.md, rust/crates/sqlty-cli/tests/cli/sibling-projects.md

r[cli.check-named-files.redundant-optional]
`redundant-optional` MUST NOT be reported when `check` names a file outside every directory
it names: whether another query needs `| None` for the field is known only from every module
of the project, which a named-files run does not read.
Verified by: rust/crates/sqlty-cli/tests/cli/named-files.md, rust/crates/sqlty-project/tests/workspace.rs

r[cli.pre-commit]
The `sqlty-check` and `sqlty-rewrite` pre-commit hooks MUST pass `--force-exclude`, so a
file the walk leaves out is not processed when pre-commit names it.
Verified by: tests/test_packaging.py::test_pre_commit_hook_skips_excluded_files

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
