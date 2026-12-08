# Divergences

Where code, docs or records disagree with the specification on main `c789bdd`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D3 | `core.engine`, `hosts.minimal`, `hosts.answers` | code and record | [#2013](https://github.com/jirikuncar/sqlty/pull/2013) and moving the Go checks |
| D5 | `hosts.answers.language-neutral` | code | `python_type` becomes the `type` of a Python answer |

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

## D5. `python_type` in every answer

Spec: answers hold no field named for a host language (`r[hosts.answers.language-neutral]`).
TypeScript columns and parameters answer `type`, as Go's do, but every `query` answer, also
to Go and TypeScript, still has `python_type` on each column
(`rust/crates/sqlty-wasm/src/lib.rs`, published in `npm/wasm/index.d.ts` and
[docs/recipes/embedding.md](../docs/recipes/embedding.md)). Close: answer the Python type
as `type` when Python asks, and drop `python_type`.
