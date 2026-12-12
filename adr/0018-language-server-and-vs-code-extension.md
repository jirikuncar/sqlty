# 0018. Language server and VS Code extension

Status: Accepted (recorded 2026-11-30 from code comments)

## Context

The language server talks to VS Code, lsp-mode and others, each with its own timing and expectations. Some LSP data is positional and cached by the client. The extension and the server ship separately, so they must agree on which features exist.

## Decisions

- The server answers `initialize` itself instead of calling lsp-server's `initialize_finish`, because lsp-mode may send a request before the `initialized` notification and `initialize_finish` would reject or mishandle it. [rust/crates/sqlty-lsp/src/lib.rs:272](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-lsp/src/lib.rs#L272)
- The server gives a running check at most one second to finish after `exit`, because VS Code kills a server that is still alive two seconds after it. [rust/crates/sqlty-lsp/src/lib.rs:257](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-lsp/src/lib.rs#L257)
- The semantic token legend keeps its order and only grows, because indices already sent to the client must never change. [rust/crates/sqlty-lsp/src/highlight.rs:24](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-lsp/src/highlight.rs#L24)
- Signature help passes parameter label offsets as byte offsets without UTF-16 conversion, which is valid only because every signature label is ASCII. [rust/crates/sqlty-lsp/src/signature.rs:44](https://github.com/jirikuncar/sqlty/blob/92f4106/rust/crates/sqlty-lsp/src/signature.rs#L44)
- Semantic tokens are requested for `.sql` files only, because VS Code shows one semantic-token provider per file and sqlty's would replace Pylance's on Python files. Servers older than the option ignore it, so they get none. [editors/vscode/src/server.ts:127](https://github.com/jirikuncar/sqlty/blob/92f4106/editors/vscode/src/server.ts#L127)
- The SQL of Python, TypeScript and JavaScript strings is painted as editor decorations from the `sqlty/tokens` request (the bundled engine's `tokens` op in Restricted Mode), in the active theme's colors, instead of a semantic token provider, so Pylance's and the TypeScript server's tokens stay. Which strings are SQL is the engine's call (the strings `sqlty check` reads), not a keyword or a grammar's; a grammar sees one string and takes no setting. A server without the request leaves the marker grammars alone, so `MINIMUM_VERSION` stays. [editors/vscode/src/paint.ts](../editors/vscode/src/paint.ts)
- `MINIMUM_VERSION` is the oldest sqlty server with every feature the extension uses, and must be bumped whenever the extension starts using a newer server feature. [editors/vscode/src/server.ts:8](https://github.com/jirikuncar/sqlty/blob/92f4106/editors/vscode/src/server.ts#L8)
- The restricted-mode test launches VS Code itself instead of using `runTests`, because `runTests` always passes `--disable-workspace-trust`, and Restricted Mode needs trust enabled with no prompt. [editors/vscode/src/test/restricted/run.ts:8](https://github.com/jirikuncar/sqlty/blob/92f4106/editors/vscode/src/test/restricted/run.ts#L8)
- Extension coverage overrides c8's default exclude, because the default leaves out the test bundles, which also execute `src/`. Only `.vscode-test` is excluded. [editors/vscode/scripts/coverage.mjs:21](https://github.com/jirikuncar/sqlty/blob/92f4106/editors/vscode/scripts/coverage.mjs#L21)

## Consequences

New semantic token types are appended to the legend. A signature label with non-ASCII text needs UTF-16 offsets first. An extension feature that needs a newer server bumps `MINIMUM_VERSION` in the same change.
