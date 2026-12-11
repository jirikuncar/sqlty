# Divergences

Where code, docs or records disagree with the specification on main `ca8cb16`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D3 | `core.engine`, `hosts.minimal`, `hosts.answers` | code | an engine judgment of how a call binds placeholders |
| D10 | `hosts.python.source.version` | code | version ranges for standard-library classes |

## D3. Go judges how sqlx binds placeholders

Spec: placeholders and diagnostics live in the engine (`r[hosts.minimal]`,
`r[core.engine]`). The engine judges the row types and parameters `sqlty-vet` declares
(`rust/crates/sqlty-wasm/src/declared.rs`), but `go/analyzer/analyzer.go` still writes two
placeholder diagnostics itself: `placeholders` reports a numbered query passed to sqlx's
`Named` functions and a `:name` query passed to the others (`param-count-mismatch`), and
`checkCall` reports `::` in a query a `Named` function binds (`param-type-mismatch`),
matching the raw text, so `'::'` in a string literal or comment also fires. The engine already
judges both for a plain constant query (`r[hosts.go.drivers]`), so the messages live twice. Close: send how
the call binds its placeholders with the declaration and judge both in the engine, from
the parsed query.

The same holds for arguments: `checkArgs` judges `SQL[R, P]` arguments against `P` and
`checkNamed` judges `:name` against struct fields and map keys in Go, writing their messages
there; Go's assignability is type information the analyzer keeps, but the counts and
messages belong to the engine ([plan](../plans/2026-12-11-go-prepared-in-mappers.md)).

## D10. Standard-library classes resolve at every version

Spec: names resolve against the configured version's standard library
(`r[hosts.python.source.version]`). `stdlib_table.rs` keeps the versions of modules only
(typeshed `VERSIONS`), so a class typeshed guards with `sys.version_info`, such as
`warnings.deprecated` (3.13) at 3.12, still resolves (`tests/mdtest/types/resolution.md`, section
before "Python version"). Close: generate class version ranges from typeshed's
`sys.version_info` guards in `scripts/generate_stdlib_types.py`.
