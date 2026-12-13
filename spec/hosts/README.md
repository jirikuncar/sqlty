# Hosts

A host is a language or runtime that SQLTy checks queries in or runs inside. The engine
holds every analysis; a host only reads its own language's syntax and types, offers the
typing surface its users write against, and calls the engine once per question
([adr/0024](../../adr/0024-host-code-stays-minimal.md)).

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
Status: divergent (D3)

r[hosts.answers]
A host MUST send the engine what its language found (template texts and value types,
struct fields, the source) and report the engine's answer as it is: source offsets, types
in the host's language, messages. It MUST NOT post-process answers with rules of its own.
Verified by: tests/hosts.test.mjs
Status: divergent (D3)

r[hosts.answers.language-neutral]
The engine's answers MUST NOT hold fields named per host language; a host's types are
derived from language-neutral kinds the engine answers (SQL type, nullability, value set,
shape).
Verified by: rust/crates/sqlty-wasm/tests/query.rs, rust/crates/sqlty-wasm/tests/template.rs

## Names

r[hosts.names]
A name a host reads as SQLTy's or as a driver's (the `SQL` wrapper and annotation, a query
helper, a driver class, function or tagged-template tag) MUST be resolved as the host
language resolves it: the binding visible where the name is used, following import aliases,
attribute access through a module and re-exports through the checked files. A name whose
binding is something else is not read, however it is spelled; a call a requirement
recognises by itself (SQLAlchemy `text()`, Django `raw`) needs no name. Every reader of a
host MUST use that one resolution. It is computed once per `(module, name)` and reused
until the file or a module it resolves through changes, at a cost linear in the bindings
of the files it reads (`r[perf.linear]`).
Status: planned (plans/2026-12-13-name-resolution.md)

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

r[hosts.parity.settings]
Every host MUST read settings with the same resolution and validation
([config.md](../config.md)).
Verified by: rust/crates/sqlty-wasm/tests/config.rs, rust/crates/sqlty-ffi/tests/ffi.rs

## WebAssembly

r[hosts.wasm.protocol]
`sqlty-wasm` MUST take one JSON request and return one JSON answer. Operations:
`config`, `project`, `schema`, `legend`, `compose`, and per source `analyze`, `complete`,
`hover`, `signature`, `format`, `breaking`, `query`, `severities`, `suppress`, `definition`,
`tokens`, `diagnostics`. An invalid request MUST answer an error object, never trap.
Verified by: rust/crates/sqlty-wasm/tests/analyze.rs, rust/crates/sqlty-wasm/tests/failures.rs, tests/wasm.test.mjs

r[hosts.wasm.panic]
A trap MUST be reported as `internal-error`, and the host MUST answer the failed request
from a fresh instance ([adr/0019](../../adr/0019-playground-architecture.md)).
Verified by: tests/playground.test.mjs

## C ABI

r[hosts.ffi]
`sqlty-ffi` MUST expose settings as `check` reads them and the `query` operation, for hosts
that link a static library.
Verified by: rust/crates/sqlty-ffi/tests/ffi.rs
