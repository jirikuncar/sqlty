# Zed extension

Requirements: `r[editor.zed]`, `r[editor.zed.registry]`. Zed users have no sqlty extension
today; `docs/vs-sqruff.md` names the gap twice.

## Design

`editors/zed`, a Rust crate Zed builds for `wasm32-wasip2` against `zed_extension_api`
0.7 (Zed 0.205 and newer), outside the `rust/` workspace, as sqruff keeps `editors/zed` in
its repository.

- `extension.toml`: id `sqlty` (question 1), one language server `sqlty` for `Python`,
  `SQL`, `TypeScript`, `TSX` and `JavaScript`, `opt_in_languages` for the last three
  (question 3), and `language_ids = { TSX = "typescriptreact" }` (Zed's default is the
  lowercased name, `tsx`, which `sqlty server` drops). Its own version, starting at 0.1.0
  and raised only when the extension changes: the registry does not tie it to sqlty's.
- `language_server_command`: `lsp.sqlty.binary` path (joined to `worktree.root_path()`
  when relative, since Zed would join it to the extension's work directory), arguments
  (default `server`) and env; else `worktree.which("sqlty")`; else the npm package
  (question 2). The npm platform packages are the only published native executables:
  GitHub Releases of sqlty carry no assets.
- No `language_server_initialization_options`: Zed merges `lsp.sqlty.initialization_options`
  into the server's itself, so the keys of `docs/recipes/editors.md` work as they are.
- No semantic token rules: every token type the server sends is a standard one that Zed's
  default rules style. Highlighting needs `"semantic_tokens": "combined"`, off by default.
- `LICENSE` symlink to the root MIT license.
- Docs: `docs/recipes/zed.md` (install, the `sql` extension for `.sql` files, opting in
  TypeScript, `binary.path`, settings, highlighting); `docs/vs-sqruff.md` drops both
  "no Zed extension" lines.

## Hosts

Only Zed changes. It runs the same `sqlty server` as every LSP client, so
`r[hosts.parity]` holds with no engine change. No Go, TypeScript or JavaScript is added
(adr/0024); the extension is Rust glue with no sqlty logic.

## Budget

No change to per-query time or scaling: the extension only picks an executable. The first
start without `sqlty` on `PATH` downloads one npm package (39 to 54 MB unpacked in 0.10.0).

## Tests

- Native `cargo test` in `editors/zed` for the pure parts: the choice between configured
  path (absolute and relative), `PATH` and npm; the npm package and binary path per
  platform, and the error for a platform with no package; the installed version used
  when the latest cannot be fetched. The calls into Zed stay one line each.
- `tests/test_zed.py`: the manifest's language ids are a subset of those `sqlty server`
  accepts (`SCRIPTS` plus `python` and `sql`), TSX maps to `typescriptreact`,
  `opt_in_languages` holds TypeScript, TSX and JavaScript, the license file is MIT, and
  the extension's dependencies are only `zed_extension_api`.
- CI job on `editors/zed` changes: `cargo fmt --check`, `cargo clippy`, `cargo test`,
  `cargo build --target wasm32-wasip2`. prek's cargo hooks cover `rust/` only, so the job
  is the guard.

## Out of scope

- Publishing: a pull request to `zed-industries/extensions` adding the submodule with
  `path = "editors/zed"`, after a manual test in Zed at that commit (a registry rule).
- A minimum server version check like VS Code's `MINIMUM_VERSION`: it would need the
  `process:exec` capability to run `sqlty version`; left out to keep the extension small.
- Tree-sitter injections for SQL strings.

## Risks

- A `sqlty` on `PATH` older than VS Code's `MINIMUM_VERSION` (0.3.0) runs unchecked.
- Zed before `opt_in_languages` support starts the server for TypeScript too.
- With ty or basedpyright also sending semantic tokens for Python, `combined` mode is
  untested.
- Code that calls Zed cannot run outside Zed: tested by hand as a dev extension, which this
  container cannot do (no Zed), so the maintainer's manual test is the end-to-end check.

## Questions

The requirements are written for the recommended answers; another answer changes them as
each option says.

### 1. Extension id

The id is the name on Zed's Extensions page and in the registry. The settings key stays
`lsp.sqlty` either way, since it is the language server's name.

(a) `sqlty`, as `ty` and `sqruff` are listed:

```toml
id = "sqlty"
name = "SQLTy"
```

(b) `sqlty-lsp`, the suffix Zed's publishing prerequisites ask of an extension that only
provides a language server:

```toml
id = "sqlty-lsp"
name = "SQLTy"
```

Recommended: (a). The registry's server extensions named after a tool keep the bare name:
`ty`, `pyrefly`, `sqruff`, `biome`, `oxc`, `typos`, `harper` (extensions.toml, 2026-12-11).
The 73 `-lsp` ids are mostly servers named after a feature (`crates-lsp`, `import-cost-lsp`).
Risk: a registry reviewer may still ask for (b), a rename before the listing.

### 2. When `sqlty` is not on the worktree's `PATH`

A uv project has sqlty in `.venv/bin`, on `PATH` only when Zed starts from the activated
environment or direnv or mise activates it.

(a) Install the native executable from npm:

```text
open app.py -> status "Downloading" (first time only)
-> <Zed data dir>/extensions/work/sqlty/node_modules/@sqlty/cli-darwin-arm64/bin/sqlty server
```

Works with no setup. The version is npm's newest, which may differ from the project's
`uv.lock`; to run the locked one:

```json
{ "lsp": { "sqlty": { "binary": { "path": ".venv/bin/sqlty" } } } }
```

(b) Start nothing and show:

```text
sqlty: no sqlty on PATH. Run `uv add --dev sqlty` and start Zed from the activated
environment, or set lsp.sqlty.binary.path.
```

The server always matches what CI runs, at the cost of a setup step for every user; the
extension has no npm code and no platform table (about 40 lines fewer).

Recommended: (a), as the ty and sqruff extensions download their server. With (b), the npm clause
of `r[editor.zed]` becomes "else report how to install sqlty".

### 3. TypeScript and JavaScript buffers

The server completes, hovers and highlights the SQL of tagged templates there and sends no
diagnostics (ESLint reports them).

(a) Start by default: opening any `.ts` file starts `sqlty server` next to the TypeScript
server, also in projects that do not use sqlty.

(b) Opt in: Python and SQL start by default; a TypeScript project names the server:

```json
{
  "languages": {
    "TypeScript": { "language_servers": ["sqlty", "..."] },
    "TSX": { "language_servers": ["sqlty", "..."] }
  }
}
```

Recommended: (b). VS Code also starts on `onLanguage:python`, `onLanguage:sql` and
`sqlty.toml` only, never on TypeScript alone. With (a), `r[editor.zed]` drops "opted in by
the user's `language_servers`".
