# Fixes for the migration lock rules

Requirements: `r[diagnostics.migrations.fixes]` and its `.concurrently`, `.if-not-exists`,
`.not-valid`, `.lock-timeout`, `.truncate` (new), `r[diagnostics.migrations.no-fix]` (new),
`r[editor.lsp.migrations]` (new),
`r[diagnostics.migrations]`, `r[diagnostics.rules.no-guess]`, `r[diagnostics.fix.scope]`,
`r[hosts.parity]`.

Today `sqlty breaking --fix` fixes only `prefer-identity` and `prefer-timestamptz`, and
`sqlty server` runs no migration rule at all: `Baseline::check_backward` calls
`breaking::compare` but not `breaking::migrations`, and `backward_of` drops every fix.

## Stages

1. Engine (`sqlty-sql/src/migrations.rs`): each fix of `r[diagnostics.migrations.fixes]`
   built from the statement's tokens, as `timestamptz_fix` does, so the CLI, `sqlty.core`
   and the mdtest harness get it through `Finding.fix`. Rule pages: `fixable: true` for
   the five rules, a "How to fix" line naming `sqlty breaking --fix`; the other Migration
   pages say why there is no fix, checked by a `tests/test_docs.py` test
   (`r[diagnostics.migrations.no-fix]`).
2. Editor (`sqlty-cli/src/server.rs`): the baseline check also runs
   `breaking::migrations` on the schema files for every direction and baseline (schema
   baselines included), as `breaking.rs` does; `backward_of` keeps the fix when the buffer
   equals the checked text (`same`), so `quick_fix` offers it.

## Hosts

- CLI `breaking --fix`: already applies `Finding.fix` of `Direction::Migration`.
- `sqlty server`: stage 2.
- WebAssembly (playground, VS Code web, ESLint) and `sqlty-vet` run no baseline, so no
  migration rules: unchanged, as today.

## Budget

A fix is built only for a reported statement, from tokens the rule already has; no new
parse. Expected cost: none on `check`, a few µs per reported statement on `breaking`.
Measured with `make bench-ab` (breaking scenario) and the migration extremes
(32k statements) for linear scaling.

## Out of scope

- `REINDEX`, `DETACH PARTITION`, `REFRESH MATERIALIZED VIEW` and `ADD UNIQUE`/`PRIMARY KEY`
  `CONCURRENTLY` (version-dependent, default partition, unique index needed, index name
  to invent).
- `NOT VALID` foreign keys of partitioned tables (PostgreSQL 18 and later only): needs the
  migration rules to read `version`.
- `missing-concurrently` still reports `DROP INDEX` of a partitioned table's index, which
  PostgreSQL can't drop `CONCURRENTLY`; its message should say so (separate fix).
- Migrations run inside an implicit transaction (gap 6): once that setting exists, the
  `CONCURRENTLY` and `constraint-scan` fixes follow it like `BEGIN`.

## Risks

- A fix that adds a statement (`VALIDATE`, `DROP INDEX`) shifts what later statements
  are judged against; the mdtest harness fails when fixing twice changes the text.
- Editor: the backward check runs on load and save, so a fix is offered only until the
  buffer changes.

## Open questions

Asked as a decision with worked examples: whether `missing-lock-timeout` fixes without
`max` (the delta says no), and whether the editor stage ships on this branch.
