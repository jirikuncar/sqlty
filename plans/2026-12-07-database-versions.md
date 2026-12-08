# Target database versions per database

> **Status:** stage 1 in review: `version` and the PostgreSQL syntax gates in `check`.

Tracks [#1848](https://github.com/jirikuncar/sqlty/issues/1848): a query valid only on a newer
server than the app supports is typed and nothing is reported.

## Stages

| Stage | What | Where |
|-------|------|-------|
| 1 | `version` key (top level and per database, inherited); PostgreSQL syntax the oldest allowed version lacks is `unsupported-syntax` in `check`, for queries in Python and `.sql` files | `sqlty-config`, `analyzer/versions.rs`, `Databases::versions`, `sqlty-project` |
| 2 | The version each function arrived in, per engine; a function missing from the oldest version is `unknown-function` with the same hint | function tables, `analyzer/functions.rs` |
| 3 | SQLite (`RETURNING` 3.35, `->`/`->>` and `unixepoch()` 3.38) and DuckDB syntax gates | `analyzer/versions.rs` |
| 4 | `RETURNING old`/`new` typed when every allowed PostgreSQL version is 18 or later; behavior that changed between allowed versions | analyzer |
| 5 | `sqlty breaking`, the ESLint plugin (`version` option), `sqlty-vet`, the WebAssembly engine and `sqlty.core` | hosts |

## Stage 1

- `version` is a specifier: clauses of `>=`, `>`, `<=`, `<`, `==` or `!=` and a version of
  dot-separated numbers, joined by commas. The oldest allowed version is the highest of the
  `>=`, `>` and `==` bounds; without one any version is allowed and nothing is reported.
- The versions ride on `Databases`, so a query a marker or `.sql` header routes to another
  database is checked with that database's versions; a project with `version` and no
  `databases` is routed like one with them.
- Gates: `MERGE` (15), `MERGE ... RETURNING`, `WHEN NOT MATCHED BY SOURCE`, `JSON_TABLE` (17),
  `IGNORE NULLS`/`RESPECT NULLS` (19). The columns stay typed.
- A database that sets another `dialect` inherits no top-level `version`.
- Gaps: `rewrite` still types such queries without a word; `sqlty.core.load_schema` cannot set
  versions, and the WebAssembly engine rejects `version` in a `sqlty.toml` and ignores it in
  editor settings, so VS Code for the web reports nothing.
