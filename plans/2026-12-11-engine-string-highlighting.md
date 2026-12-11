# Color the SQL strings sqlty reads in VS Code

Requirements: `r[editor.vscode.highlighting]`, `r[editor.lsp.tokens]`,
`r[editor.vscode.grammars]`; `r[editor.lsp.features]` changed (the stale "requested for
`.sql` files only" now names `highlighting.languages`). Unchanged: `r[editor.lsp.legend]`,
`r[editor.lsp.stale]`, `r[editor.vscode]`, `r[hosts.python.marker]` and its children,
`r[hosts.typescript.eslint]`.

## Why decorations

A TextMate grammar sees text only, so it cannot know helpers, `[[functions]]` or receiver
types. VS Code uses the first semantic token provider that answers for a buffer
(vscode#135602), so sqlty's tokens in Python or TypeScript would replace Pylance's or the
TypeScript server's. Decorations overlay both. The decision goes in adr/0018.

## Engine

- `check::sites` keeps only helper calls with a literal (check.rs `sites`); driver calls
  (`driver_calls_in`) and unmarked `SQL[...]("...")` wrappers (`marked_strings`,
  `highlights_within` drop them) are missing, and `decode` skips t-strings. Add them to the
  completion starts, which also gives completion and hover in those strings.
- Out of scope, as the requirement says: a query bound to a name and passed later, query
  variants, `psycopg.sql` compositions.

## Hosts

- `sqlty server`: `sqlty/tokens` answers `{version, data}` for every read buffer while
  `highlighting.enable` is on, and is listed in `experimental`. worker.rs computes the
  completion context only when completion, definition or `highlights(language)` is on: also
  when highlighting is on. Schema reloads re-check, and the publish triggers a new request.
- VS Code: a decoration type per legend token type (modifiers not shown), colors
  contributed as `sqlty.sql.<type>` with Dark+/Light+/high-contrast defaults. After each
  `publishDiagnostics` of a visible Python, TypeScript or JavaScript buffer, and when an
  editor becomes visible, ask that buffer's client (multi-root: `rootOf(uri)`) for tokens;
  drop an answer whose version is not `document.version`; cache per document and version
  for split views. Restricted Mode and web: the same path through the wasm `tokens` op,
  replacing today's Python semantic token provider (engine.ts) that hides Pylance's tokens.
  An older server without the capability: grammars only, as `HIGHLIGHTING_VERSION` gates
  today.
- Strings the grammars color keep the theme's colors; the decorations skip them.
- Neovim, Helix, Emacs, Pygments, playground: unchanged.

## Tests

- `rust/crates/sqlty-lsp/tests/highlighting.rs`: `sqlty/tokens` answers a Python buffer
  under `highlighting.languages = ["sql"]` (the standard request still answers null); a
  helper call, a driver call, an unmarked `SQL[...]` and a t-string get tokens, a
  keyword-led plain string and a marked string none; the version is the buffer's.
- `editors/vscode/src/test/unit/highlighting.test.ts`: tokens to decorations per type;
  stale version dropped; off setting and empty answer clear them; old server untouched.
- `editors/vscode/src/test/restricted`: Restricted Mode paints decorations, registers no
  semantic token provider.
- Grammar suite (vscode-textmate + vscode-oniguruma) for `r[editor.vscode.grammars]`.

## Docs

`docs/recipes/vscode.md` Highlighting (helper and `SQL[T]` strings now colored, Restricted
Mode), `sqlty.highlighting.enable` description in package.json, adr/0018,
`docs/vs-inline-sql.md` (also its stale "Python only" claim).

## Budget

No change to analysis. A token request locates the read queries from the last check and
lexes them (as the standard request does). Add a `sqlty/tokens` row to `benchmarks/lsp.py`:
latency and server CPU per edit on the 100-query buffer against main, and 1x to 32x
queries for linear scaling.

## Out of scope

Go (`sqlty-vet` reads Go, not the server) and Rust (no checks): marker only. Untitled
buffers and notebooks (the server reads `file` buffers only).

## Risks

Decoration colors approximate the theme's; the color appears one check after the edit.

## Open questions

1. Strings the grammars already color keep the theme's TextMate colors (no palette change
   for marked strings), so a file can mix theme colors and sqlty's palette. Alternative:
   decorate marked strings too, for one palette and name colors (tables, columns).
