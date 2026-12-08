# Divergences

Where code, docs or records disagree with the specification on main `c789bdd`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D5 | `hosts.answers.language-neutral` | code | `python_type` becomes the `type` of a Python answer |

## D5. `python_type` in every answer

Spec: answers hold no field named for a host language (`r[hosts.answers.language-neutral]`).
TypeScript columns and parameters answer `type`, as Go's do, but every `query` answer, also
to Go and TypeScript, still has `python_type` on each column
(`rust/crates/sqlty-wasm/src/lib.rs`, published in `npm/wasm/index.d.ts` and
[docs/recipes/embedding.md](../docs/recipes/embedding.md)). Close: answer the Python type
as `type` when Python asks, and drop `python_type`.
