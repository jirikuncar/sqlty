# Fixes for the migration lock rules

Requirements: `r[diagnostics.migrations.fixes]` with its `.runner`, `.concurrently`,
`.if-not-exists`, `.not-valid`, `.lock-timeout` and `.truncate` (new); read:
`r[diagnostics.migrations]`, `r[diagnostics.migrations.runner]`,
`r[diagnostics.migrations.concurrently-advice]`, `r[diagnostics.migrations.sections]`,
`r[diagnostics.rules.no-guess]`, `r[diagnostics.fix.scope]`, `r[hosts.parity]`.

Today `sqlty breaking --fix` fixes only `prefer-identity` and `prefer-timestamptz`.

## Work

- Engine: a module `migrations/fixes.rs` in `sqlty-sql` that builds the edits of a reported
  statement from the tokens and schema the rule already has. `Finding.fix` carries them to the
  CLI, `sqlty.core` and the mdtest harness, which apply it today.
- Rule pages: `fixable: true` and a line under "How to fix" for `missing-concurrently`,
  `concurrent-index-if-not-exists`, `constraint-scan`, `missing-lock-timeout` and
  `truncate-cascade`; `docs/migration-safety.md`, `docs/vs-squawk.md` and the `sqlty-breaking`
  skill say what `--fix` writes.

It starts after [#2344](https://github.com/jirikuncar/sqlty/pull/2344), which moves the first
three rules out of `migrations.rs`, and [#2339](https://github.com/jirikuncar/sqlty/pull/2339),
which applies `DROP INDEX CONCURRENTLY` to the schema.

## Hosts

`breaking` is the only host that judges migrations, so WebAssembly, ESLint and `sqlty-vet` do
not change.

## Inputs

Thousands of statements in a file, a `TRUNCATE ... CASCADE` over a long chain or a cycle of
keys, an `ALTER TABLE` with thousands of constraints, no final `;`, CRLF, a comment between any
two words, quoted names.

## Cost

Nothing on `check`. On `breaking`, a few tokens per reported statement, no new parse. The names
of `TRUNCATE` are linear in the keys it follows. Measured with `make bench-ab` (breaking) and a
case in `tests/scaling.rs`.

## Out of scope

- The editor: `sqlty server` runs no migration rule today. A change of its own.
- `REINDEX`, `DETACH PARTITION`, `REFRESH MATERIALIZED VIEW`, `ADD UNIQUE` and `ADD PRIMARY KEY`
  `CONCURRENTLY`: each has a condition SQLTy does not check yet (a system catalog, a default
  partition, a unique index) or an index name to invent.
- Moving a statement out of a tool's transaction, such as adding `-- +goose NO TRANSACTION`: it
  changes how the other statements of the file run.

## Risks

- A `SET lock_timeout` lasts for the connection. Where an application runs its migrations on a
  pooled connection, its later queries keep the value.
- `DROP INDEX CONCURRENTLY IF EXISTS` also drops a valid index of that name that no migration
  created.
- `CREATE INDEX CONCURRENTLY` after a `SET lock_timeout` the file already has can time out and
  leave an invalid index, as with an index written that way by hand.

## Open question

The value of `SET lock_timeout` without `max`: `'2s'` in this delta.
