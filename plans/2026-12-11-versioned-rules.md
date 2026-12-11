# Rules and documentation links per server version

Requirements: `r[sql.types.rule-versions]`, `r[sql.types.rule-version-filter]`,
`r[sql.docs-version]`, `r[diagnostics.explain]`. Builds on `r[sql.dialect.versions]` and the
`version` key ([plan](2026-12-07-database-versions.md)).

## Stages

| Stage | What | Where |
|-------|------|-------|
| 1 | Each engine gets a documentation base per version: PostgreSQL `docs/{14..19}/`, MySQL `refman/{8.0,8.4,9.x}/en/`, SQLite one unversioned site, DuckDB `docs/{1.x,stable}/`; the newest is the default | `rules/dialects.toml` or `signatures.rs` |
| 2 | Rule format: `versions.<engine>` (specifier) and `docs.<engine>` (page) next to `reference.<engine>`; the compiler requires both for every cited engine and checks the page exists in the generated function catalog's pages where it can | `rules/compile.rs`, all `*.inference.toml` (about 520 rules, filled by a script from the catalog's page per function and the release column) |
| 3 | `applies` takes the oldest allowed version; a rule outside its versions does not match | `analyzer/inference.rs`, `analyzer/functions.rs` |
| 4 | Links: `--explain`, `-- docs:` mdtest kind, hover, completion and signature help build the URL from the oldest allowed version, raised to the rule's lower bound and lowered to the newest published | `signatures.rs`, `sqlty-lsp`, CLI, wasm |
| 5 | Rule pages: the generated rule reference lists each rule's versions and link | `docs/` generator |

## Hosts

CLI (`--explain`), `sqlty server` hover/completion/signature help, the wasm playground and
VS Code read the same engine answer, so links agree (`r[hosts.parity]`). Go and TypeScript
code does not change.

## Budget

The version check is one comparison of a pre-parsed bound per candidate rule, only when
`version` is set. Measured with `make bench-ab` (per-query CPU, x1 and x4).

## Out of scope

- Lint rules (`docs/reference/rules/`): migration rules judge statements, not versions.
- Per-overload function gates beyond what rule versions give.

## Open questions

1. Lint rule pages: also show the engines and versions each rule applies to?
2. DuckDB: link `stable` or the numbered archive of the oldest allowed version?
