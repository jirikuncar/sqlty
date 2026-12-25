# Editors

The language server, the VS Code and Zed extensions and the docs playground.

## Language server

r[editor.lsp.features]
`sqlty server` MUST offer, in Python strings and `.sql` files: diagnostics as you type,
code actions for fixes, fix-all, rewrite, strip and format (`source.format.sqlty`),
completion (with resolve), hover, signature help, go to definition and semantic tokens
(requested for `.sql` files only).
Verified by: rust/crates/sqlty-lsp/tests/server.rs, rust/crates/sqlty-lsp/tests/completion.rs, rust/crates/sqlty-lsp/tests/definition.rs, rust/crates/sqlty-lsp/tests/highlighting.rs, tests/test_lsp.py

r[editor.lsp.ignore]
For each diagnostic of a Python or `.sql` buffer on the requested range, `sqlty server` MUST
offer the quick fix `Ignore <rule> on this line`, after the rule's own fix and once per rule
and line. It writes the comment `--add-ignore` writes for that rule on the line
`sqlty check` reports it on, merged into one that is there (`r[diagnostics.suppression]`),
and is never the preferred action. The engine the web hosts run does not offer it. Where
`--add-ignore` skips the line, because it ends inside a string, continues, has a `# type:`
comment or spells an ignore comment in its SQL, and for `internal-error` and `unused-ignore`, nothing is offered. The edit is made from the buffer's
text and the diagnostics already published: a request never starts a check.
Verified by: rust/crates/sqlty-lsp/tests/server.rs::a_quick_fix_ignores_the_rule_on_its_line, rust/crates/sqlty-lsp/tests/server.rs::a_line_offers_to_ignore_a_rule_once, rust/crates/sqlty-lsp/tests/server.rs::an_ignore_joins_the_comment_that_is_there, rust/crates/sqlty-lsp/tests/server.rs::no_ignore_lands_inside_a_string, rust/crates/sqlty-lsp/tests/server.rs::a_sql_file_ignores_with_a_sql_comment

r[editor.lsp.stale]
A check result for an older version of a document MUST be dropped; completion and hover
MUST NOT wait for a check other than a buffer's first.
Verified by: rust/crates/sqlty-lsp/tests/server.rs

r[editor.lsp.sync]
`sqlty server` MUST ask the client for incremental document sync and apply each change of
a `didChange` in order: a change with a range replaces that range, counted in the
negotiated position encoding (UTF-8 bytes or UTF-16 code units), and one without a range
replaces the whole text. A character past the end of its line counts as the end of that
line, before its line break; a line past the last as the end of the text; and a range that
ends before it starts as empty at its start. A typed character then costs a message the
size of the edit, not of the file.
Verified by: rust/crates/sqlty-lsp/tests/server.rs

r[editor.lsp.redundant-optional]
`sqlty server` MUST report `redundant-optional` on a buffer as `check` of its workspace
root reports it on the saved file: a field some query of another module needs `| None` for
is not reported. It MUST read each other module from its buffer while one is open, else from
the disk as it was at the start, when the buffer closed or when a configuration or `.sql` file
last changed. An edit checks the edited buffer only.
Verified by: rust/crates/sqlty-cli/tests/server.rs::a_closed_buffer_is_read_from_the_disk_again, rust/crates/sqlty-lsp/tests/server.rs::open_buffers_are_read_before_any_is_checked, rust/crates/sqlty-project/tests/workspace.rs::a_buffer_leaves_out_the_optional_fields_another_module_needs, rust/crates/sqlty-project/tests/workspace.rs::a_buffer_agrees_with_check_on_a_row_type_nested_below_a_script_folder, rust/crates/sqlty-project/tests/workspace.rs::a_buffer_reads_what_the_module_of_the_row_type_and_a_long_import_chain_need, rust/crates/sqlty-project/tests/workspace.rs::an_open_excluded_file_needs_no_optional_field, rust/crates/sqlty-project/tests/workspace.rs::a_buffer_keeps_an_optional_field_only_its_own_module_loads

r[editor.lsp.legend]
The semantic token legend MUST only grow and keep its order
([adr/0018](../adr/0018-language-server-and-vs-code-extension.md)).
Verified by: rust/crates/sqlty-lsp/tests/highlighting.rs

r[editor.lsp.breaking]
In the editor the forward breaking check MUST run with every check, and the backward one
when the workspace loads and when a saved schema or configuration changes.
Verified by: tests/test_lsp.py

## Editors and the playground

r[editor.vscode]
The VS Code extension MUST run `sqlty server` on the desktop and the WebAssembly engine on
VS Code web, refuse a server older than `MINIMUM_VERSION`, and in Restricted Mode check
with the bundled engine until the workspace is trusted.
Verified by: editors/vscode/src/test/extension.test.ts, editors/vscode/src/test/restricted

r[editor.zed]
The Zed extension MUST declare the language server `sqlty` for Python and SQL (the
`SQL` language of Zed's `sql` extension) and, opted in by the user's `language_servers`,
for TypeScript, TSX and JavaScript, under the language identifiers `sqlty server` reads
(`python`, `sql`, `typescript`, `typescriptreact`, `javascript`). It MUST run
`sqlty server` from `lsp.sqlty.binary.path` (a relative path resolved against the
worktree root), else `sqlty` on the worktree's `PATH`, else the native executable of the
newest `@sqlty/cli-<os>-<arch>` npm package, installed in its work directory and kept in
use when the registry cannot be reached or an update fails.
Verified by: tests/test_zed.py, editors/zed/tests/command.rs

r[editor.zed.registry]
`editors/zed` MUST meet the publishing prerequisites of Zed's extension registry, so it
can be listed with `path = "editors/zed"`: a kebab-case id without `zed` or `extension`,
an MIT license file in that directory, and no bundled server.
Verified by: tests/test_zed.py::test_the_extension_meets_the_registry_prerequisites

r[editor.playground]
The docs playground MUST run the WebAssembly engine in the browser with no server, offer
Python, TypeScript (ESLint) and Go examples, and keep share links up to 8000 characters
([adr/0019](../adr/0019-playground-architecture.md)).
Verified by: tests/playground.test.mjs, scripts/check_playground.py

r[editor.playground.commands]
The playground's commands MUST carry the names of the VS Code extension's commands.
Verified by: tests/playground.test.mjs
