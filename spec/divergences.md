# Divergences

Where code, docs or records disagree with the specification on main `ca8cb16`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D2 | `sql.dialect.tiers` | stale docs | docs fix |
| D3 | `core.engine`, `hosts.minimal`, `hosts.answers` | code | an engine judgment of how a call binds placeholders |
| D4 | `core.engine`, `hosts.minimal`, `hosts.answers` | code | the variant merge in the engine |
| D5 | `hosts.answers.language-neutral` | record and code | one `type` field per answer, ADR amendment |
| D6 | `hosts.parity` | code | TypeScript reports Row type rules, not `row-type` |
| D8 | `diagnostics.suppression` | stale record | ADR fix |

## D2. Dialect tiers and the engine page

Spec: DuckDB has a specified type mapping and function catalog (`r[sql.dialect.tiers]`).
[docs/reference/engine.md](../docs/reference/engine.md) says only PostgreSQL, MySQL and
SQLite are specified and the rest best effort, while
[types.md](../docs/reference/types.md) checks DuckDB with `tests/test_duckdb_types.py`.
The same page says Python resolves row types for `check`; they are read in Rust
(`rust/crates/sqlty-python/src/types/`), and `src/sqlty` holds no resolver. Close: update
`engine.md`.

## D3. Go judges how sqlx binds placeholders

Spec: placeholders and diagnostics live in the engine (`r[hosts.minimal]`,
`r[core.engine]`). The engine judges the row types and parameters `sqlty-vet` declares
(`rust/crates/sqlty-wasm/src/declared.rs`), but `go/analyzer/analyzer.go` still writes two
placeholder diagnostics itself: `placeholders` reports a numbered query passed to sqlx's
`Named` functions and a `:name` query passed to the others (`param-count-mismatch`), and
`checkCall` reports `::` in a query a `Named` function binds (`param-type-mismatch`),
matching the raw text, so `'::'` in a string literal or comment also fires. Close: send how
the call binds its placeholders with the declaration and judge both in the engine, from
the parsed query.

## D4. The ESLint plugin merges variant answers

Spec: hosts report answers as they are (`r[hosts.answers]`). `npm/eslint-plugin/index.js`
checks each variant of a template and merges the answers itself: it removes duplicates,
drops `row-type` when the variants disagree, and turns a missing row type into a fix or a
suggestion by `enforceType`. Close: send the variants in one request and merge them in the
engine.

## D5. Per-language fields in engine answers

Spec: answers hold language-neutral kinds, never a field per host language
(`r[hosts.answers.language-neutral]`). The `query` answer of `sqlty-wasm` sets
`typescript` on each column and parameter for TypeScript and `python_type` on every
column (`rust/crates/sqlty-wasm/src/lib.rs`, published in `npm/wasm/index.d.ts`), while Go
columns answer `type`; the Consequences of
[adr/0024](../adr/0024-host-code-stays-minimal.md) expect answers to grow per-language
fields (`typescript`, `go`). Close: answer each host's type as `type`, drop `python_type`,
and amend ADR 0024.

## D6. One row type mismatch, three rule names

Spec: hosts report the same rule for the same mismatch (`r[hosts.parity]`).
`tests/hosts.test.mjs` asserts that `SELECT home FROM contacts` with a wrong row type is
`narrow-type` in Python, `row-type` in TypeScript (not a documented rule) and
`column-type-mismatch` in Go. Decided 2026-12-08: the rule follows the kind of
declaration (`r[hosts.parity]`), so Python and Go already agree and TypeScript type
arguments report `column-type-mismatch` and the other Row type rules instead of
`row-type`. Close: change the ESLint answer and the test.

## D8. Line counting in the suppression record

Spec: lines are counted as `ast` counts them, a lone `\r` included
(`r[diagnostics.suppression]`). The code does (`rust/crates/sqlty-python/src/lines.rs`),
but [adr/0009](../adr/0009-python-source-matches-cpython.md) still says suppressions count
lines at `\n` only. Close: reword the ADR bullet.
