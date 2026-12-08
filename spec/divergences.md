# Divergences

Where code, docs or records disagree with the specification on main `a0ad11f`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D1 | `python.source.cpython` | stale record | ADR and doc fix |
| D2 | `sql.dialect.tiers` | stale docs | docs fix |
| D3 | `hosts.minimal`, `hosts.answers` | code | [#2013](https://github.com/jirikuncar/sqlty/pull/2013) |
| D4 | `hosts.minimal`, `hosts.answers` | code | [#2014](https://github.com/jirikuncar/sqlty/pull/2014) |
| D5 | `hosts.answers.language-neutral` | record and code | ADR amendment, #2013, TypeScript onto kinds |
| D6 | `hosts.parity` | code | decision on one rule name |
| D7 | `diagnostics.rules.severity` | docs | rule page or default |
| D8 | `diagnostics.suppression` | stale record | ADR fix |

## D1. Unparsed Python "falls back to Python"

Spec: a module the Rust parser declines is checked from its strings alone
(`r[python.source.unparsed]`). Today the code does that (`check::unparsed` in
`rust/crates/sqlty-python/src/check.rs`), but [adr/0009](../adr/0009-python-source-matches-cpython.md)
and the module doc of `rust/crates/sqlty-python/src/parse.rs` still say the caller falls
back to Python, which was removed with the Python backend in
[#1156](https://github.com/jirikuncar/sqlty/pull/1156). Close: reword both.

## D2. Dialect tiers and the engine page

Spec: DuckDB has a specified type mapping and function catalog (`r[sql.dialect.tiers]`).
[docs/reference/engine.md](../docs/reference/engine.md) says only PostgreSQL, MySQL and
SQLite are specified and the rest best effort, while
[types.md](../docs/reference/types.md) checks DuckDB with `tests/test_duckdb_types.py`.
The same page says Python resolves row types for `check`; they are read in Rust
(`rust/crates/sqlty-python/src/types/`), and `src/sqlty` holds no resolver. Close: update
`engine.md`.

## D3. Go keeps SQL-to-Go type tables

Spec: type mapping lives in the engine (`r[hosts.minimal]`). `go/analyzer/types.go`
(`goTypes`, 262 lines) maps SQL types to Go types per dialect in Go. Close:
[#2013](https://github.com/jirikuncar/sqlty/pull/2013) moves the mapping into `sqlty-wasm`.

## D4. The ESLint plugin composes and judges in JavaScript

Spec: placeholders, offsets and row types come from the engine (`r[hosts.answers]`).
`npm/eslint-plugin/core.js` composes SQL from template quasis (`compose`), decides what a
driver sends (`sent`) and writes row types (`rowType`). Close:
[#2014](https://github.com/jirikuncar/sqlty/pull/2014) moves them behind one engine call.

## D5. Per-language fields in engine answers

Spec: answers hold language-neutral kinds, never a field per host language
(`r[hosts.answers.language-neutral]`). The `query` answer of `sqlty-wasm` sets
`typescript` on each column and parameter (`rust/crates/sqlty-wasm/src/lib.rs`), and the
Consequences of [adr/0024](../adr/0024-host-code-stays-minimal.md) expect answers to grow
per-language fields (`typescript`, `go`). [#2013](https://github.com/jirikuncar/sqlty/pull/2013)
answers Go through kinds (`src/kind.rs`) instead. Close: amend ADR 0024, merge #2013, move
TypeScript onto kinds.

## D6. One row type mismatch, three rule names

Spec: hosts report the same rule for the same mismatch (`r[hosts.parity]`).
`tests/hosts.test.mjs` asserts that `SELECT home FROM contacts` with a wrong row type is
`narrow-type` in Python, `row-type` in TypeScript (not a documented rule) and
`column-type-mismatch` in Go. Close: pick one rule per kind of mismatch (Python's
`SQL[tuple[...]]` wrapper is the `rewrite` group, a declared row type the `row-type`
group) and make every host report it; needs the maintainer's decision.

## D7. `dynamic-query` ships off without a reason

Spec: a rule that ships off names on its page the rule or workflow it conflicts with
(`r[diagnostics.rules.severity]`). `docs/reference/rules/dynamic-query.md` has default
`ignore` and gives no such reason; every other rule that ships off does. Close: state the
conflict on the page, or turn the rule on.

## D8. Line counting in the suppression record

Spec: lines are counted as `ast` counts them, a lone `\r` included
(`r[diagnostics.suppression]`). The code does (`rust/crates/sqlty-python/src/lines.rs`),
but [adr/0009](../adr/0009-python-source-matches-cpython.md) still says suppressions count
lines at `\n` only. Close: reword the ADR bullet.
