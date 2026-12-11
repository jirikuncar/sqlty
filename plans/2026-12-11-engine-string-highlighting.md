# Color the SQL strings sqlty reads in VS Code

Requirements: `r[editor.vscode.highlighting]`, `r[editor.vscode.grammars]`. Unchanged:
`r[editor.lsp.features]`, `r[editor.lsp.legend]`, `r[hosts.python.marker]` and its
children, `r[hosts.typescript.eslint]`.

## Why not the grammar or semantic tokens

A TextMate grammar sees text only, so it cannot know helpers, `[[functions]]` or receiver
types. VS Code uses one semantic token provider per buffer (vscode#135602), so sqlty's tokens
in Python or TypeScript would replace Pylance's or the TypeScript server's. Decorations
overlay both.

## Hosts

- `sqlty server`: a `sqlty/tokens` request (params and answer of
  `textDocument/semanticTokens/full`) answers for every buffer it reads while
  `highlighting.enable` is on. `highlighting.languages` keeps its meaning for the standard
  requests, which Emacs and Neovim setups rely on to keep one server coloring a buffer.
- VS Code desktop: after each check of a Python, TypeScript or JavaScript buffer, and when
  an editor becomes visible, asks the server for the buffer's tokens and sets one decoration
  per token kind. Colors are contributed (`sqlty.sql.keyword`, ...) with Dark+/Light+
  defaults. The marker grammars stay: they color before the first check, and Go and Rust,
  which the server does not read.
- VS Code web and Restricted Mode, Neovim, Helix, Emacs, Pygments, playground: unchanged.

## Tests

- `rust/crates/sqlty-lsp/tests/highlighting.rs`: `sqlty/tokens` answers a Python buffer
  when `highlighting.languages` is `["sql"]` (the standard request still answers null); a
  helper call and a driver call get tokens, a keyword-led plain string none.
- `editors/vscode/src/test/unit/highlighting.test.ts`: decodes a token answer into
  decorations per kind; clears them when highlighting is off or the answer is empty.
- `editors/vscode/src/test/extension.test.ts` (merge queue): a fixture with a helper call,
  a driver call and a keyword-led plain string.
- Grammar suite (vscode-textmate + vscode-oniguruma) for `r[editor.vscode.grammars]`.

## Docs

`docs/recipes/vscode.md` Highlighting; `docs/vs-inline-sql.md` (also its stale "Python
only" claim: TS/JS, Rust and Go grammars shipped).

## Budget

No change to analysis. A token request locates the buffer's queries from the last check and
lexes them again (as the standard request does today); measure with `benchmarks/lsp.py` (100-query buffer, token request latency and server CPU per edit)
against main, and at 1x to 32x queries for linear scaling.

## Out of scope

Go (`sqlty-vet` reads Go, not the server) and Rust (no checks): marker only.

## Risks

Decoration colors approximate the theme's; a decoration lags the edit by one check.
