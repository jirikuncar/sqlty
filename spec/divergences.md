# Divergences

Where code, docs or records disagree with the specification on main `c789bdd`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D3 | `core.engine`, `hosts.minimal`, `hosts.answers` | code | an engine judgment of how a call binds placeholders |
| D5 | `hosts.answers.language-neutral` | code | `python_type` becomes the `type` of a Python answer |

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

## D5. `python_type` in every answer

Spec: answers hold no field named for a host language (`r[hosts.answers.language-neutral]`).
TypeScript columns and parameters answer `type`, as Go's do, but every `query` answer, also
to Go and TypeScript, still has `python_type` on each column
(`rust/crates/sqlty-wasm/src/lib.rs`, published in `npm/wasm/index.d.ts` and
[docs/recipes/embedding.md](../docs/recipes/embedding.md)). Close: answer the Python type
as `type` when Python asks, and drop `python_type`.
