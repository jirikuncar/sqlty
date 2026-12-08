# Surfaces

The commands and options are normative as generated into
[docs/reference/cli.md](../docs/reference/cli.md) from the clap definitions of
`sqlty-cli`; the requirements below say what each surface guarantees.

## Command line

r[surfaces.cli.one]
One CLI, `sqlty-cli`, MUST implement every command; the Python package's `sqlty` and the
native executable (npm, Homebrew, GitHub Releases) MUST run the same code and print the
same output for the same input.
Verified by: rust/crates/sqlty-cli/tests/native.rs, tests/test_cli.py

r[surfaces.cli.commands]
The commands are `rewrite`, `strip`, `format`, `check`, `complete`, `breaking`, `rule`,
`skill`, `server` and `version`. `rewrite`, `strip`, `format`, `check` and `complete` take
files or directories (default `.`) and the common options.
Verified by: rust/crates/sqlty-cli/tests/cli.rs, tests/test_docs.py

r[surfaces.cli.check-preview]
`rewrite` and `strip` with `--check` or `--diff` MUST change no file and exit 1 when a file
would change.
Verified by: rust/crates/sqlty-cli/tests/cli.rs

r[surfaces.cli.watch]
`check --watch` MUST re-check after a change to a checked file, schema, query file or
configuration, re-checking only modules the change can affect, with output identical to a
fresh `check`.
Verified by: rust/crates/sqlty-cli/tests/watch.rs

r[surfaces.cli.complete]
`complete FILE:LINE:COL` MUST complete exactly where `check` checks a query, with the
file's own settings; a column is counted in characters, not bytes.
Verified by: tests/test_core_invariants.py::test_completion_finds_what_check_reads, tests/mdtest/completion/completion.md

r[surfaces.cli.parallel]
`check` MUST use every available core, with no option to change it, and its output MUST
not depend on the number of cores.
Verified by: tests/test_threads.py::test_check_modules_reports_what_check_source_does

## Language server

r[surfaces.lsp.features]
`sqlty server` MUST offer, in Python strings and `.sql` files: diagnostics as you type,
code actions for fixes, fix-all, rewrite, strip and format (`source.format.sqlty`),
completion (with resolve), hover, signature help, go to definition and semantic tokens
(requested for `.sql` files only).
Verified by: rust/crates/sqlty-lsp/tests/server.rs, rust/crates/sqlty-lsp/tests/completion.rs, rust/crates/sqlty-lsp/tests/definition.rs, rust/crates/sqlty-lsp/tests/highlighting.rs, tests/test_lsp.py

r[surfaces.lsp.stale]
A check result for an older version of a document MUST be dropped; completion and hover
MUST NOT wait for a check other than a buffer's first.
Verified by: rust/crates/sqlty-lsp/tests/server.rs

r[surfaces.lsp.legend]
The semantic token legend MUST only grow and keep its order
([adr/0018](../adr/0018-language-server-and-vs-code-extension.md)).
Verified by: rust/crates/sqlty-lsp/tests/highlighting.rs

r[surfaces.lsp.breaking]
In the editor the forward breaking check MUST run with every check, and the backward one
when the workspace loads and when a saved schema or configuration changes.
Verified by: tests/test_lsp.py

## Editors and the playground

r[surfaces.vscode]
The VS Code extension MUST run `sqlty server` on the desktop and the WebAssembly engine on
VS Code web, refuse a server older than `MINIMUM_VERSION`, and in Restricted Mode check
with the bundled engine until the workspace is trusted.
Verified by: editors/vscode/src/test/extension.test.ts, editors/vscode/src/test/restricted

r[surfaces.playground]
The docs playground MUST run the WebAssembly engine in the browser with no server, offer
Python, TypeScript (ESLint) and Go examples, and keep share links up to 8000 characters
([adr/0019](../adr/0019-playground-architecture.md)).
Verified by: tests/playground.test.mjs, scripts/check_playground.py

r[surfaces.playground.commands]
The playground's commands MUST carry the names of the VS Code extension's commands.
Verified by: tests/playground.test.mjs

## Python API

r[surfaces.python-api]
`sqlty` exports `SQL`, `SQLTemplate`, `Bound`, `NoParams`, `UNTYPED`, `JSON` and
`row_form`; `sqlty.core`
exports the functions in its `__all__`, each documented in
[python-api.md](../docs/reference/python-api.md) with a runnable example. A public name
MUST NOT change without a release note.
Verified by: tests/test_docs.py, tests/test_public_api_tests.py

r[surfaces.skills]
`sqlty skill` MUST print the Agent Skills shipped in `skills/`, list them, and install them
into a directory.
Verified by: rust/crates/sqlty-cli/tests/cli/skill.md
