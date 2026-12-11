# Rules and documentation links per server version

Requirements: `r[sql.types.rule-versions]`, `r[sql.types.rule-version-filter]`,
`r[sql.docs-version]`, `r[diagnostics.explain]`. Builds on `r[sql.dialect.versions]` and the
`version` key ([plan](2026-12-07-database-versions.md)).

## Done

Rules carry `versions.<database>` and `docs.<database>` (all 960, links checked live); the
compiler requires both. `src/docs.rs` lists the published manuals (PostgreSQL 14 to 19,
MySQL 8.0 and 8.4, DuckDB 2.0; SQLite and ClickHouse unversioned). The routed schema
carries the oldest allowed release, so `applies` drops rules outside it, also for a
database without a schema (now routed to an empty schema, `Catalog::absent`) and one a
query names. `--explain`, `-- docs:`, hover and signature help link that version.

## Left

- A rule page per inference rule (none is generated today) could list versions and links.
- The function catalog's `since` is per name, not per overload: `reverse(bytea)` (18)
  falls through to the `text` rule on 17.
- The wasm `Rule` type, the playground and Python `explain_select` do not show the link yet.
- Completion shows no documentation link, so it has nothing to version.

## Budget

The version check is one integer comparison per candidate rule, skipped without `version`.
Measured with `make bench-ab` (per-query CPU, x1 and x4).
