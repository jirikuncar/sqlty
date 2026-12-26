---
title: "SQLTy vs Squawk: PostgreSQL migration linting"
description: "SQLTy vs Squawk: both lint PostgreSQL migrations for locks and rewrites. SQLTy also knows the existing schema and the code that queries it."
keywords:
  - "Squawk alternative"
  - "Squawk"
  - "PostgreSQL migration linter"
  - "zero-downtime migrations"
verified: "0.10.0"
---

# SQLTy vs Squawk

Both lint PostgreSQL migrations for statements that lock tables or rewrite them under load.
[Squawk](https://github.com/sbdchd/squawk) is the established migration linter: a Rust CLI,
language server and formatter that lints the SQL files you pass it, with almost 80 rules. SQLTy
lints the new statements of your schema files against a baseline revision, so it knows every
existing table and column, and it knows the Python code that has to keep working while the
migration runs.

## Quick comparison

| | Squawk 2.77 | SQLTy 0.10 |
|-|-------------|-----------|
| Reads | The SQL files or stdin you pass | New statements in the `schema` files (`migrations` in the next release), against a git revision or snapshot |
| Knows the existing schema | No: only tables created in the same transaction | Yes: every table and column of the baseline |
| Type changes | Flags every `ALTER COLUMN ... TYPE` | Only those that rewrite the table, from the column's current type |
| Dropped columns | Flags every drop | Flags a drop only when a query of the other revision still reads it |
| Rules | 79, including schema style (`prefer-text-field`, `prefer-bigint-over-int`) | 17 migration rules, plus the query and row type rules; the next release has 18, with 6 opt-in schema style and 11 opt-in security rules |
| Queries PostgreSQL rejects | In the language server, not the CLI: 37 of 43, when the tables are created in the same file | `sqlty check` and the editor: all 43 in the next release |
| Transactions | Follows `BEGIN` and `COMMIT`; `assume_in_transaction` for files a tool wraps in one | Follows `BEGIN` and `COMMIT` |
| Suppression | `-- squawk-ignore rule` | `-- sqlty: ignore[rule]` on or above the statement |
| PostgreSQL version | `--pg-version` | [`version`](reference/configuration.md#version) for queries (next release); the migration rules ignore it |
| Python code | Not read | Queries checked against both schemas |
| MigrationPilot benchmark, 33 hazards (strict) | 20 (Squawk 2.62), with 1 false positive in 17 safe cases | 28 (33 with query-aware `breaking`), no false positives |

## Where SQLTy is stronger

- **Context.** It knows the old schema, so it skips metadata-only type changes and new tables,
  and it reports a drop only when code still reads the column.
- **Code and migration together.** `sqlty breaking` checks old code against the new schema and
  new code against the old one, the two mixes of a rolling deploy.
- **Transaction-shape rules**, such as multi-table locks, locked backfills and unbatched backfills.

## Where Squawk is stronger

- **Breadth of style rules** (`ban-*`, `prefer-*`) that apply to any SQL file.
- **No setup:** it runs on any file, with no baseline revision.
- **A PostgreSQL version setting** for version-specific migration advice.
- **Maturity:** a widely used linter with a GitHub Action and docs for each framework.

## Which should you choose?

Choose Squawk for a fast, context-free gate on any migration file, or when the code querying
the database isn't in the same repository.

Choose SQLTy when migrations live next to the Python code that queries the same tables, and
you want one tool to judge the migration and the code that has to keep working through it.

Use both. They don't conflict, and Squawk's style rules complement SQLTy's context-aware lock rules.

## What SQLTy is missing

- Migration rules that follow the PostgreSQL version.
- Fixes for the lock rules: `sqlty breaking --fix` fixes only the `prefer-identity`
  and `prefer-timestamptz` style rules.

## Common questions

### Does SQLTy need a database to check migrations?

No. It replays the migrations at the baseline revision and at your working tree.

## Sources

- [Squawk rules](https://squawkhq.com/docs/rules), [CLI and `.squawk.toml`](https://squawkhq.com/docs/cli)
  and [Alembic usage](https://squawkhq.com/docs/web-frameworks), Squawk 2.77.0
- 43 invalid PostgreSQL queries written from the checks in Squawk's source, so they favour Squawk,
  run through the Squawk 2.77.0 language server and SQLTy built from main (2026-12-26)
- [MigrationPilot](https://github.com/mickelsamuel/migrationpilot) `bench/corpus` at 157bcc5: 56 labelled files. SQLTy was measured on the rule branches released in 0.9.0 (2026-11-20); Squawk 2.62.0's score comes from the benchmark's own table.
