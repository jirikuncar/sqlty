# Color SQL strings without a marker in VS Code

Requirements: `r[editor.vscode.grammars]`, `r[editor.vscode.grammars.marker]`,
`r[editor.vscode.grammars.keyword]`. Unchanged: `r[hosts.python.marker]`,
`r[hosts.python.marker.no-marker]`, `r[editor.lsp.features]`.

## Hosts

- VS Code: each begin rule of the five grammars in `editors/vscode/syntaxes/` accepts the
  keyword start next to the marker. VS Code grammar contributions take no setting or
  `when` clause, so the rule is always on.
- `sqlty server`, the wasm playground, Pygments, ESLint and Go: unchanged. They color only
  the strings `sqlty check` reads, so in VS Code a keyword-led string is colored and not
  checked, elsewhere neither.

## Tests

`editors/vscode/src/test/unit/grammars.test.ts` tokenizes each case of the requirements
with vscode-textmate and vscode-oniguruma (dev dependencies) against the bundled host
grammars, one suite per grammar, and asserts `meta.embedded.sql` on or off.

## Docs

`docs/recipes/vscode.md` Highlighting: `plain = "SELECT ..."` becomes colored; a colored
string is not necessarily checked. `docs/vs-inline-sql.md`: trigger row, "Python only"
(stale since TS/JS, Rust and Go grammars shipped) and "What SQLTy is missing".

## Budget

No engine change, so per-query check time is untouched. Tokenizing time is measured with
the test harness on 1x to 32x copies of a file of keyword-led and plain strings, before and
after: it must stay linear and within noise of the marker-only grammars.

## Out of scope

Lowercase SQL, `MERGE`, `VALUES`, `CREATE`/`ALTER`/`DROP`, `EXPLAIN`, `(SELECT`, a leading
comment, and TS/JS `'...'` or `"..."` strings.

## Risks

All-caps UI text such as `"DELETE ACCOUNT"` is colored.
