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

- `check::query_starts`: helper calls with a literal plus driver calls (`driver_calls_in`),
  for the server, the bundled engine, the Python API (Pygments) and mdtests, which also gives
  completion and hover in driver strings.
- Out of scope, as the requirement says: unmarked `SQL[...]("...")` outside a call,
  unmarked t-strings, a query bound to a name and passed later, query variants,
  `psycopg.sql` compositions.

## Hosts

- `sqlty server`: `sqlty/tokens` answers `{version, data}` for every read buffer while
  `highlighting.enable` is on, and is listed in `experimental`. worker.rs computes the
  completion context only when completion, definition or `highlights(language)` is on: also
  when highlighting is on. Schema reloads re-check, and the publish triggers a new request.
- VS Code: a decoration type per style the active theme gives a token type and modifiers
  (semantic token colors, else the default TextMate scope; user customizations, also
  per theme), refreshed on theme and setting changes. After each
  `publishDiagnostics` of a visible Python, TypeScript or JavaScript buffer, and when an
  editor becomes visible, ask that buffer's client (multi-root: `rootOf(uri)`) for tokens;
  drop an answer whose version is not `document.version`; cache per document and version
  for split views. Restricted Mode and web: the same path through the wasm `tokens` op,
  replacing today's Python semantic token provider (engine.ts) that hides Pylance's tokens.
  An older server without the capability: grammars only, as `HIGHLIGHTING_VERSION` gates
  today.
- Marked strings are decorated too (one palette, names colored); the grammars color them
  until the first check.
- Neovim, Helix, Emacs: unchanged. Pygments and the playground gain driver calls.

## Tests

- `rust/crates/sqlty-lsp/tests/highlighting.rs`: `sqlty/tokens` answers a Python buffer
  under `highlighting.languages = ["sql"]` (the standard request still answers null); a
  marked string gets tokens, none while highlighting is off; the version is the buffer's.
  Driver and helper starts: `sqlty-project` workspace test, wasm `analyze.rs`, mdtest.
- `editors/vscode/src/test/unit/paint.test.ts`: tokens to decorations per style;
  stale version dropped; off setting and empty answer clear them; old server untouched.
- `editors/vscode/src/test/restricted`: Restricted Mode paints decorations, registers no
  semantic token provider.
- Grammars: `editors/vscode/src/test/extension.test.ts` (`_workbench.captureSyntaxTokens`).

## Docs

`docs/recipes/vscode.md` Highlighting (helper and driver strings now colored, Restricted
Mode), `sqlty.highlighting.enable` description in package.json, adr/0018,
`docs/vs-inline-sql.md` (also its stale "Python only" claim).

## Budget

No change to analysis. A token request locates the read queries from the last check and
lexes them, the same work as `lsp_highlight` measures. The completion context now also
scans driver calls, linearly (about 2.7 µs per call); the bundled engine builds starts only
for the ops that read them. Measured 2026-12-12 against main (bench-ci, 3 interleaved
runs): LSP open, edit and highlight within noise, Python per file 21.8 µs vs ruff 58.5 µs.

## Out of scope

Go (`sqlty-vet` reads Go, not the server) and Rust (no checks): marker only. Untitled
buffers and notebooks (the server reads `file` buffers only).

## Risks

Decoration colors approximate the theme's; the color appears one check after the edit.

## Decisions

Colors: the theme's semantic token colors, painted (Jiri, 2026-12-12).
