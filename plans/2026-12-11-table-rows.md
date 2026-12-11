# Table size hints for backfill rules

Requirements: `r[config.table-rows]` (new), `r[diagnostics.migrations.small-tables]` (new),
`r[config.keys]` (adds `table-rows`). Read and still true: `r[config.validation]`,
`r[config.databases]`, `r[diagnostics.migrations]`.

## Why

`unbatched-backfill` and `locked-backfill` report a backfill of a lookup table of a few
hundred rows as of one with millions; today the only remedies are an ignore comment per
statement or turning the rule off. pgfence reads row counts (`--stats-file`, or
`pg_stat_user_tables` with `--db-url`) and leaves tables under 10K rows unchanged
([README](https://github.com/flvmnt/pgfence#readme)); sqlty
takes the hint from configuration, since `check` never connects to a database.

## Shape

```toml
[tool.sqlty.table-rows]
countries = 250
```

- `sqlty-config` validates the key, so every host agrees. Cases in
  `rust/crates/sqlty-config/tests/config.rs`: `-1`, `2.5`, `"250"`, an inline table,
  `users` beside `"public.users"` (same table), `[databases.x] table-rows`; each exits 2
  naming the file. `extend` merges it key by key (`sqlty-project/src/settings.rs`).
- `sqlty_sql::migrations::check_with` takes the small tables beside the baseline and skips
  them where it skips tables the migration created for these two rules.
- `sqlty breaking` passes the hints; the Python `check_migrations` API is unchanged.
- The mdtest harness (`rust/mdtest/python.rs` `migration_diagnostics`) forwards the hints.
- Docs: configuration key section and `extend` merge list, the two rule pages'
  Configuration (only `< 10000` matters), generated key table, and the comparison page
  `docs/vs-migrationpilot.md`, which says sqlty has no table size awareness.

## Hosts

CLI only: the playground, VS Code, ESLint and Go do not run migration rules.

## Budget

One hash lookup per backfill statement, after the existing checks; no SQL analysis change.
Measured (release CLI, median of 7 interleaved runs, `breaking --against` a snapshot, one
`UPDATE` per table): 2,000 backfills main 129 ms, branch 127 ms (133 ms with 2,000 hints);
8,000 backfills main 440 ms, branch 444 ms (449 ms hinted). Linear: 4x input, 3.4x time.

## Out of scope

- `table-rows` per `[databases.NAME]`.
- A configurable threshold, and other size-dependent rules (`table-rewrite`,
  `constraint-scan`, `missing-concurrently`).
- Reading sizes from a database or a stats file.
