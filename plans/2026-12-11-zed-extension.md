# Zed extension

Requirements: `r[editor.zed]`, `r[editor.zed.registry]`. Zed users have no sqlty extension
today; `docs/vs-sqruff.md` names the gap.

## Design

`editors/zed`, a Rust crate built by Zed for `wasm32-wasip2` against `zed_extension_api`
0.7, outside the `rust/` workspace (as sqruff keeps `editors/zed` in its repository).

- `extension.toml`: one language server `sqlty` for `Python`, `SQL`, `TypeScript`, `TSX`
  and `JavaScript`, with `language_ids` mapping them to `python`, `sql`, `typescript`,
  `typescriptreact` and `javascript` (the ids `sqlty server` accepts; Zed's default for
  `TSX` would be `tsx`), and `opt_in_languages` for the last three (question 3).
- `language_server_command`: `lsp.sqlty.binary` path and arguments from the settings, else
  `worktree.which("sqlty")`, else `npm_install_package("@sqlty/cli-<os>-<arch>", latest)`
  and `node_modules/@sqlty/cli-<os>-<arch>/bin/sqlty[.exe]`. The npm platform packages are
  the only published native executables (GitHub Releases carry no assets). Offline, the
  installed version is used.
- `language_server_initialization_options`: `lsp.sqlty.initialization_options` as is, the
  same keys as `docs/recipes/editors.md`.
- No semantic token rules: the server's token types are standard ones Zed's default rules
  style. The docs tell users to set `"semantic_tokens": "combined"` for highlighting.
- `LICENSE` symlink to the root MIT license; version in `scripts/bump_version.py`.
- Docs: `docs/recipes/zed.md`; `docs/vs-sqruff.md` drops "no Zed extension yet".

## Hosts

Only Zed changes. It runs the same `sqlty server` as every LSP client, so
`r[hosts.parity]` holds with no engine change. No Go, TypeScript or JavaScript is added
(adr/0024); the extension is Rust glue with no sqlty logic.

## Budget

No change to per-query time or scaling: the extension only picks an executable. The first
start without `sqlty` on `PATH` downloads one npm package (39 to 54 MB unpacked in 0.10.0).

## Tests

- Unit tests (native `cargo test` in `editors/zed`) for the executable choice and the npm
  package and path per platform; the functions that call Zed stay one line each.
- `tests/test_zed.py`: the manifest's language ids are the ones `sqlty server` accepts
  (`SCRIPTS` plus `python` and `sql`), its version is sqlty's, the license is MIT.
- CI job for `editors/zed` changes: `cargo test`, `cargo clippy`,
  `cargo build --target wasm32-wasip2`.

## Out of scope

- Publishing to the registry: a pull request to `zed-industries/extensions` adding the
  submodule with `path = "editors/zed"`, made by the maintainer after a manual test in Zed.
- A minimum server version check (VS Code's `MINIMUM_VERSION`): the extension cannot run
  `sqlty version` without a process capability.
- Highlighting of SQL strings with tree-sitter injections.

## Risks

- Zed's `semantic_tokens` is off by default, and with ty or basedpyright also sending tokens
  for Python the result in `combined` mode is untested.
- Code that calls Zed cannot run outside Zed, so it is tested by hand in a dev extension.

## Open questions

### 1. Extension id

The id is the name in Zed's Extensions page and in the registry; the settings key stays
`lsp.sqlty` either way, since it is the language server's name, not the extension's.

(a) `sqlty`, as `ty` and `sqruff` are listed today:

```toml
# editors/zed/extension.toml
id = "sqlty"
name = "SQLTy"
```

(b) `sqlty-lsp`, the suffix Zed's publishing prerequisites ask of an extension that only
provides a language server:

```toml
id = "sqlty-lsp"
name = "SQLTy"
```

Recommended: (b). Reviewers of `zed-industries/extensions` enforce the prerequisites on new
submissions; `ty` and `sqruff` predate or slipped past the rule.

### 2. When `sqlty` is not on the worktree's `PATH`

A uv project has sqlty in `.venv/bin`, which is on `PATH` only when Zed starts from the
activated environment (or direnv, mise, ... activate it).

(a) Install the native executable from npm:

```text
open app.py -> status bar "Downloading sqlty" (first time, 39-54 MB)
-> ~/Library/Application Support/Zed/extensions/work/sqlty-lsp/node_modules/
   @sqlty/cli-darwin-arm64/bin/sqlty server
```

It works with no setup. The version is npm's newest, which may differ from the project's
`uv.lock`; a user who wants the locked one sets:

```json
{ "lsp": { "sqlty": { "binary": { "path": ".venv/bin/sqlty" } } } }
```

(b) Show an error and start nothing:

```text
sqlty: no sqlty on PATH. Run `uv add --dev sqlty` and start Zed from the activated
environment, or set lsp.sqlty.binary.path.
```

The server always matches what CI runs, at the cost of a setup step for every user, and
the extension has about 40 fewer lines (no npm code, no platform table).

Recommended: (a), as ty, ruff and sqruff download their server.

### 3. TypeScript and JavaScript buffers

The server completes, hovers and highlights the SQL of tagged templates there and sends no
diagnostics (ESLint reports them).

(a) Start by default: opening any `.ts` file starts `sqlty server` next to the TypeScript
server, also in projects that do not use sqlty.

(b) Opt in (`opt_in_languages = ["TypeScript", "TSX", "JavaScript"]`): Python and SQL start
by default; a TypeScript project names the server:

```json
{
  "languages": {
    "TypeScript": { "language_servers": ["sqlty", "..."] },
    "TSX": { "language_servers": ["sqlty", "..."] }
  }
}
```

Recommended: (b). Someone who installs a sqlty extension writes Python with sqlty, but a
TypeScript project of theirs rarely uses the ESLint plugin; VS Code also starts on
`onLanguage:python`, `onLanguage:sql` and `sqlty.toml` only, never on TypeScript alone.
