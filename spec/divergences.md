# Divergences

Where code, docs or records disagree with the specification on main `c789bdd`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D3 | `core.engine`, `hosts.minimal`, `hosts.answers` | code and record | [#2013](https://github.com/jirikuncar/sqlty/pull/2013) and moving the Go checks |
| D4 | `core.engine`, `hosts.minimal`, `hosts.answers` | code and record | [#2014](https://github.com/jirikuncar/sqlty/pull/2014) and the variant merge |
| D5 | `hosts.answers.language-neutral` | record and code | ADR amendment, #2013, TypeScript and the C ABI onto kinds |
| D6 | `hosts.parity` | code | TypeScript reports Row type rules, not `row-type` |

## D3. Go keeps SQL-to-Go type tables

Spec: type mapping, placeholders and diagnostics live in the engine (`r[hosts.minimal]`,
`r[core.engine]`). In Go today:

- `go/analyzer/types.go` (`goTypes`, 262 lines) maps SQL types to Go types per dialect;
- `go/analyzer/analyzer.go` spells placeholders per dialect (`placeholder`) and writes its
  own diagnostics, messages and fixes for rows, fields, composites and parameters
  (`checkRow`, `checkField`, `checkComposite`, `checkParams`): `column-type-mismatch`,
  `nullable-mismatch`, `redundant-optional`;
- the Context of [adr/0024](../adr/0024-host-code-stays-minimal.md) says the Go tables
  already moved into the engine.

Close: [#2013](https://github.com/jirikuncar/sqlty/pull/2013) moves the type mapping into
`sqlty-wasm`; the row, field and parameter checks need an engine operation of their own.

## D4. The ESLint plugin composes and judges in JavaScript

Spec: placeholders, offsets and row types come from the engine, and hosts report answers
as they are (`r[hosts.answers]`). In the ESLint plugin today:

- `npm/eslint-plugin/core.js` composes SQL from template quasis (`compose`), decides what
  a driver sends (`sent`) and writes row types (`rowType`);
- `npm/eslint-plugin/index.js` merges the answers of a template's variants: it drops
  `row-type` when they disagree, removes duplicates, and turns `row-type-without-rows`
  into a fix or a suggestion by `enforceType`;
- the Context of [adr/0024](../adr/0024-host-code-stays-minimal.md) says the ESLint logic
  already moved into the engine.

Close: [#2014](https://github.com/jirikuncar/sqlty/pull/2014) moves `core.js` behind one
engine call; the variant merge needs to move too.

## D5. Per-language fields in engine answers

Spec: answers hold language-neutral kinds, never a field per host language
(`r[hosts.answers.language-neutral]`). The `query` answer of `sqlty-wasm` sets
`typescript` on each column and parameter (`rust/crates/sqlty-wasm/src/lib.rs`), `sqlty-ffi`
sets `go_type` on each (`rust/crates/sqlty-ffi/src/lib.rs`, read by `go/engine/query.go`),
and the
Consequences of [adr/0024](../adr/0024-host-code-stays-minimal.md) expect answers to grow
per-language fields (`typescript`, `go`). [#2013](https://github.com/jirikuncar/sqlty/pull/2013)
answers Go through kinds (`src/kind.rs`) instead. Close: amend ADR 0024, merge #2013, move
TypeScript and the C ABI onto kinds.

## D6. One row type mismatch, three rule names

Spec: hosts report the same rule for the same mismatch (`r[hosts.parity]`).
`tests/hosts.test.mjs` asserts that `SELECT home FROM contacts` with a wrong row type is
`narrow-type` in Python, `row-type` in TypeScript (not a documented rule) and
`column-type-mismatch` in Go. Decided 2026-12-08: the rule follows the kind of
declaration (`r[hosts.parity]`), so Python and Go already agree and TypeScript type
arguments report `column-type-mismatch` and the other Row type rules instead of
`row-type`. Close: change the ESLint answer and the test.
