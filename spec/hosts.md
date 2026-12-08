# Hosts

A host is a language or runtime that sqlty checks queries in or runs inside. The engine
holds every analysis; a host only reads its own language's syntax and types, offers the
typing surface its users write against, and calls the engine once per question
([adr/0024](../adr/0024-host-code-stays-minimal.md)).

| Host | Reads | Reaches the engine through |
|------|-------|----------------------------|
| Python package, CLI, `sqlty server` | Python source, `.sql` files | the crates directly (`sqlty-ext`, `sqlty-cli`, `sqlty-lsp`) |
| Docs playground, VS Code web, `@sqlty/wasm` | Python, TypeScript, Go in the browser | `sqlty-wasm` (JSON in, JSON out) |
| ESLint plugin | TypeScript and JavaScript tagged templates | `sqlty-wasm` |
| Go module, `sqlty-vet` | Go source and types (`go/types`) | `sqlty-ffi` (C ABI, cgo) |

## Division of work

r[hosts.minimal]
Go (`go/`) and TypeScript or JavaScript (`npm/`, `editors/`, `docs/assets/playground/`)
MUST keep only: reading their language's syntax and type information, the typing surface
users write against, editor and runtime glue, and calls to the engine. SQL and type
mapping, placeholders, offsets between a query and its source, severities and diagnostics
MUST live in the engine.
Verified by: tests/hosts.test.mjs
Status: divergent (D3, D4)

r[hosts.answers]
A host MUST send the engine what its language found (template texts and value types,
struct fields, the source) and report the engine's answer as it is: source offsets, types
in the host's language, messages. It MUST NOT post-process answers with rules of its own.
Verified by: tests/hosts.test.mjs
Status: divergent (D3, D4)

r[hosts.answers.language-neutral]
The engine's answers MUST NOT hold fields named per host language; a host's types are
derived from language-neutral kinds the engine answers (SQL type, nullability, value set,
shape).
Status: divergent (D5)

## Parity

r[hosts.parity]
For the same source, settings and schema, the CLI, `sqlty server`, `sqlty.core`, the
WebAssembly engine (playground, VS Code web, ESLint) and `sqlty-vet` MUST report the same
rules, severities, messages, fixes and types. A deliberate difference MUST be named in a
requirement. A row type that does not fit its query MUST be reported under the same rule
in every host, chosen by the kind of declaration: a `SQL[tuple[...]]` wrapper type by the
Rewrite rules (`narrow-type`, `stale-type`), a declared row (Go struct, TypeScript type
argument, Python class) by the Row type rules (`column-type-mismatch`,
`nullable-mismatch`, ...). No host reports a rule name that has no page.
Verified by: tests/hosts.test.mjs, tests/test_threads.py::test_check_modules_reports_what_check_source_does, rust/crates/sqlty-wasm/tests/analyze.rs
Status: divergent (D6)

r[hosts.parity.settings]
Every host MUST read settings with the same resolution and validation
([configuration.md](configuration.md)).
Verified by: rust/crates/sqlty-wasm/tests/config.rs, rust/crates/sqlty-ffi/tests/ffi.rs

## Go

r[hosts.go.surface]
`sqlty.SQL[R, P]` MUST type a query string with its row struct and parameters, and `pgxq`
MUST run it with pgx v5; neither links the engine nor needs cgo.
Verified by: go/pgxq/pgxq_test.go

r[hosts.go.vet]
`sqlty-vet`, under `go vet` and as a golangci-lint plugin, MUST check every `SQL[R, P]`
against the schema of the nearest configuration above each Go file, report each finding
on one line naming its rule, and offer the engine's fixes as suggested fixes.
Verified by: go/analyzer/analyzer_test.go, go/golangci/plugin_test.go

r[hosts.go.one-line]
A finding's text MUST be one line, because query text is untrusted and CI systems run
workflow commands from output lines ([adr/0001](../adr/0001-checking-never-runs-user-code.md)).
Verified by: go/analyzer/analyzer_test.go

## TypeScript and JavaScript

r[hosts.typescript.eslint]
`@sqlty/eslint-plugin` rule `sqlty/check-sql` MUST check the tagged templates named by
`targets` for postgres.js, node-postgres, mysql2 and better-sqlite3 against the schema, and
`--fix` MUST write each query's row type as its type argument.
Verified by: npm/eslint-plugin/test/check-sql.test.js, tests/typescript.test.mjs

r[hosts.typescript.types]
Each column's TypeScript type MUST be what the configured driver returns
(pg-types 2.2 for node-postgres, postgres.js 3.4) ([adr/0012](../adr/0012-python-types-follow-the-drivers.md)).
Verified by: tests/typescript.test.mjs

## WebAssembly

r[hosts.wasm.protocol]
`sqlty-wasm` MUST take one JSON request and return one JSON answer. Operations:
`config`, `project`, `schema`, `legend`, and per source `analyze`, `complete`, `hover`,
`signature`, `format`, `breaking`, `query`, `severities`, `definition`, `tokens`,
`diagnostics`. An invalid request MUST answer an error object, never trap.
Verified by: rust/crates/sqlty-wasm/tests/analyze.rs, rust/crates/sqlty-wasm/tests/failures.rs, tests/wasm.test.mjs

r[hosts.wasm.panic]
A trap MUST be reported as `internal-error`, and the host MUST answer the failed request
from a fresh instance ([adr/0019](../adr/0019-playground-architecture.md)).
Verified by: tests/playground.test.mjs

## C ABI

r[hosts.ffi]
`sqlty-ffi` MUST expose settings as `check` reads them and the `query` operation, for hosts
that link a static library.
Verified by: rust/crates/sqlty-ffi/tests/ffi.rs
