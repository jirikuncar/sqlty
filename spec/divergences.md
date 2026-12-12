# Divergences

Where code, docs or records disagree with the specification on main `ca8cb16`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D3 | `core.engine`, `hosts.minimal`, `hosts.answers` | code | an engine judgment of how a call binds placeholders |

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
the parsed query. The analyzer also decides in Go which calls take a query and how they
scan and bind (`takesQuery`, `scansInto`, `remaps`, `prepares`, `isOption`, `rewrites`),
facts `r[hosts.minimal]` puts in the engine; stage 3 of
[plans/2026-12-12-driver-files.md](../plans/2026-12-12-driver-files.md) moves them into driver
definitions.
