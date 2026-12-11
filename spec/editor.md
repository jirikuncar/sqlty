# Editors

The language server, the VS Code and Zed extensions and the docs playground.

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

## Editors and the playground

r[editor.vscode]
The VS Code extension MUST run `sqlty server` on the desktop and the WebAssembly engine on
VS Code web, refuse a server older than `MINIMUM_VERSION`, and in Restricted Mode check
with the bundled engine until the workspace is trusted.
Verified by: editors/vscode/src/test/extension.test.ts, editors/vscode/src/test/restricted

r[editor.zed]
The Zed extension MUST run `sqlty server` for Python and SQL buffers, and for TypeScript,
TSX and JavaScript buffers once the user names `sqlty` in their `language_servers`, under
the language identifiers the server reads (`python`, `sql`, `typescript`,
`typescriptreact`, `javascript`). It MUST run the executable at `lsp.sqlty.binary.path`,
else `sqlty` on the worktree's `PATH`, else the native executable of the newest
`@sqlty/cli-<os>-<arch>` npm package, which it installs in its own work directory and
keeps using when the registry cannot be reached. It MUST pass
`lsp.sqlty.initialization_options` to the server unchanged, and leave starting the server
in an untrusted worktree to Zed's worktree trust.
Status: planned (plans/2026-12-11-zed-extension.md)

r[editor.zed.registry]
`editors/zed` MUST meet the publishing prerequisites of Zed's extension registry: an MIT
license file in that directory, a version equal to sqlty's (`scripts/bump_version.py`), and
a build for `wasm32-wasip2`, so it can be listed with `path = "editors/zed"`.
Status: planned (plans/2026-12-11-zed-extension.md)

r[editor.playground]
The docs playground MUST run the WebAssembly engine in the browser with no server, offer
Python, TypeScript (ESLint) and Go examples, and keep share links up to 8000 characters
([adr/0019](../adr/0019-playground-architecture.md)).
Verified by: tests/playground.test.mjs, scripts/check_playground.py

r[editor.playground.commands]
The playground's commands MUST carry the names of the VS Code extension's commands.
Verified by: tests/playground.test.mjs
