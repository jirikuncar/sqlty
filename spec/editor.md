# Editors

The language server, the VS Code extension and the docs playground.

## Language server

r[editor.lsp.features]
`sqlty server` MUST offer, in Python strings and `.sql` files: diagnostics as you type,
code actions for fixes, fix-all, rewrite, strip and format (`source.format.sqlty`),
completion (with resolve), hover, signature help, go to definition and semantic tokens
(requested for `.sql` files only).
Verified by: rust/crates/sqlty-lsp/tests/server.rs, rust/crates/sqlty-lsp/tests/completion.rs, rust/crates/sqlty-lsp/tests/definition.rs, rust/crates/sqlty-lsp/tests/highlighting.rs, tests/test_lsp.py

r[editor.lsp.stale]
A check result for an older version of a document MUST be dropped; completion and hover
MUST NOT wait for a check other than a buffer's first.
Verified by: rust/crates/sqlty-lsp/tests/server.rs

r[editor.lsp.legend]
The semantic token legend MUST only grow and keep its order
([adr/0018](../adr/0018-language-server-and-vs-code-extension.md)).
Verified by: rust/crates/sqlty-lsp/tests/highlighting.rs

r[editor.lsp.breaking]
In the editor the forward breaking check MUST run with every check, and the backward one
when the workspace loads and when a saved schema or configuration changes.
Verified by: tests/test_lsp.py

r[editor.lsp.migrations]
With a baseline set, the editor MUST report the findings of the Migration, Schema style and
Security rules on the schema files as `sqlty breaking` does (`r[diagnostics.migrations]`),
whatever the direction: when the workspace loads and when a saved schema or configuration
changes. It MUST offer each fix of `r[diagnostics.migrations.fixes]` as a
code action while the buffer holds the text that was checked.
Status: planned (plans/2026-12-11-migration-lock-fixes.md)

## Editors and the playground

r[editor.vscode]
The VS Code extension MUST run `sqlty server` on the desktop and the WebAssembly engine on
VS Code web, refuse a server older than `MINIMUM_VERSION`, and in Restricted Mode check
with the bundled engine until the workspace is trusted.
Verified by: editors/vscode/src/test/extension.test.ts, editors/vscode/src/test/restricted

r[editor.playground]
The docs playground MUST run the WebAssembly engine in the browser with no server, offer
Python, TypeScript (ESLint) and Go examples, and keep share links up to 8000 characters
([adr/0019](../adr/0019-playground-architecture.md)).
Verified by: tests/playground.test.mjs, scripts/check_playground.py

r[editor.playground.commands]
The playground's commands MUST carry the names of the VS Code extension's commands.
Verified by: tests/playground.test.mjs
