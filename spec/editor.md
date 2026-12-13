# Editors

The language server, the VS Code and Zed extensions and the docs playground.

## Language server

r[editor.lsp.features]
`sqlty server` MUST offer, in Python strings and `.sql` files: diagnostics as you type,
code actions for fixes, fix-all, rewrite, strip and format (`source.format.sqlty`),
completion (with resolve), hover, signature help, go to definition and semantic tokens
(for the languages `highlighting.languages` lists, `.sql` only from VS Code).
Verified by: rust/crates/sqlty-lsp/tests/server.rs, rust/crates/sqlty-lsp/tests/completion.rs, rust/crates/sqlty-lsp/tests/definition.rs, rust/crates/sqlty-lsp/tests/highlighting.rs, tests/test_lsp.py

r[editor.lsp.tokens]
A `sqlty/tokens` request (the parameters and answer of `textDocument/semanticTokens/full`)
MUST answer, while `highlighting.enable` is on, the tokens of every query string
`r[editor.vscode.highlighting]` names in any buffer the server reads, whatever
`highlighting.languages` lists, so an editor can paint them without registering a token
provider. The answer MUST name the document version it was computed for, and the server
MUST advertise the request in its `experimental` capabilities.
Verified by: rust/crates/sqlty-lsp/tests/highlighting.rs::sqlty_tokens_answer_whatever_the_languages_and_name_the_version, rust/crates/sqlty-lsp/tests/server.rs::completion_hover_and_highlighting_are_advertised_unless_off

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

r[editor.vscode.highlighting]
The VS Code extension MUST color the SQL of every query string the engine reads in a
Python, TypeScript or JavaScript buffer: marked (`r[hosts.python.marker]`), the argument
of `SQL[...]` (`r[hosts.python.marker.wrapper]`), a string literal passed directly to an
annotated or `[[functions]]` helper or a driver call (`r[hosts.python.marker.helpers]`,
`r[hosts.python.marker.drivers]`), and the templates of
`sqlty.typescript.targets` that `r[hosts.typescript.tags]` reads; until the first check the grammars (`r[editor.vscode.grammars]`)
color marked strings. It colors each token as the active theme colors its type and
modifiers of `r[editor.lsp.legend]` (its semantic token colors, else VS Code's default
TextMate scope for the type, with the user's `editor.semanticTokenColorCustomizations` and
`editor.tokenColorCustomizations`), after each check of the buffer's current version,
through `sqlty server` on the desktop and through the bundled engine in Restricted Mode and
on VS Code web (Python only there). It MUST NOT register a semantic token provider for
these languages, so the language server's tokens stay, and MUST NOT paint an answer
computed for an older version. A string neither read nor marked MUST keep its language's
colors, also when it starts with a SQL keyword (`plain = "SELECT id FROM users"`). `sqlty.highlighting.enable` turns it
off; a server without `sqlty/tokens` leaves the grammars alone.
Verified by: editors/vscode/src/test/unit/paint.test.ts, editors/vscode/src/test/unit/extension.test.ts, editors/vscode/src/test/unit/engine.test.ts, tests/mdtest/highlighting/highlighting.md

r[editor.vscode.grammars]
The VS Code extension's grammars MUST color as SQL, with no server, a Python string
(single or triple-quoted, f- or t-string; not raw or bytes), a TypeScript or JavaScript
template literal, a Rust string or raw string with up to three `#` (not byte or C strings)
and a Go string or raw string whose source text starts, after spaces or tabs, with `--sql`,
or with `-- sql` followed by spaces or tabs, an optional `-- ...` comment, and a line end or
a `\n` or `\r` escape; in a triple-quoted Python string also on its first line that is not
blank. A later literal of an implicit concatenation is colored only when it starts that
way itself. `r[hosts.python.marker]` decides what is checked: the grammars also color
`--sql SELECT 1`, a comment. The extension MUST default
`rust-analyzer.semanticHighlighting.strings.enable` to `false`, since rust-analyzer's string
tokens paint over the grammar in VS Code.
Verified by: editors/vscode/src/test/extension.test.ts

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
