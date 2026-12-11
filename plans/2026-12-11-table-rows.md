# Table size hints for backfill rules

Requirements: `r[config.table-rows]` (new), `r[diagnostics.migrations.small-tables]` (new),
`r[config.keys]` (adds `table-rows`). Read and still true: `r[config.validation]`,
`r[config.databases]`, `r[diagnostics.migrations]`.

## Why

`unbatched-backfill` and `locked-backfill` report a backfill of a lookup table of a few
hundred rows as of one with millions; today the only remedies are an ignore comment per
statement or turning the rule off. pgfence reads row counts (`--stats-file`, or
`pg_stat_user_tables` with `--db-url`) and leaves tables under 10K rows unchanged; sqlty
takes the hint from configuration, since `check` never connects to a database.

## Shape

```toml
[tool.sqlty.table-rows]
countries = 250
```

- `sqlty-config` validates the key (non-negative integer per table), so every host agrees.
- `sqlty_sql::migrations::check_with` takes the small tables beside the baseline and skips
  them where it skips tables the migration created for these two rules.
- `sqlty breaking` passes the hints; the Python `check_migrations` API is unchanged.
- Docs: configuration key section, the two rule pages' Configuration, generated key table.

## Hosts

CLI only: the playground, VS Code, ESLint and Go do not run migration rules.

## Budget

One hash lookup per backfill statement, after the existing checks; no SQL analysis change.
Measured with an interleaved A/B of `sqlty breaking` on a generated migration of many
backfills, with and without hints, at 1x and 4x size.

## Out of scope

- `table-rows` per `[databases.NAME]`.
- A configurable threshold, and other size-dependent rules (`table-rewrite`,
  `constraint-scan`, `missing-concurrently`).
- Reading sizes from a database or a stats file.
