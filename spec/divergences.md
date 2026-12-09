# Divergences

Where code, docs or records disagree with the specification on main `ca8cb16`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D3 | `core.engine`, `hosts.minimal`, `hosts.answers` | code | an engine judgment of declared Go rows and parameters |
| D5 | `hosts.answers.language-neutral` | record and code | one `type` field per answer, ADR amendment |

## D3. Go judges row types and parameters

Spec: placeholders and diagnostics live in the engine (`r[hosts.minimal]`,
`r[core.engine]`). The engine answers Go types per column and parameter, but
`go/analyzer/analyzer.go` writes its own diagnostics, messages and fixes for rows, fields,
composites and parameters (`checkRow`, `checkField`, `checkComposite`, `checkParams`:
`column-type-mismatch`, `nullable-mismatch`, `redundant-optional`), and the placeholder
checks of sqlx calls (`placeholders`, `::` in `checkCall`). Close: send the declared row
and parameters with the query and judge them in the engine.

## D5. Per-language fields in engine answers

Spec: answers hold language-neutral kinds, never a field per host language
(`r[hosts.answers.language-neutral]`). The `query` answer of `sqlty-wasm` sets
`typescript` on each column and parameter for TypeScript and `python_type` on every
column (`rust/crates/sqlty-wasm/src/lib.rs`, published in `npm/wasm/index.d.ts`), while Go
columns answer `type`; the Consequences of
[adr/0024](../adr/0024-host-code-stays-minimal.md) expect answers to grow per-language
fields (`typescript`, `go`). Close: answer each host's type as `type`, drop `python_type`,
and amend ADR 0024.
