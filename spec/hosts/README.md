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
| Go module, `sqlty-vet` | Go source and types (`go/types`) | `sqlty service` (JSON lines over a pipe) |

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

## Service

r[hosts.service]
`sqlty service VERSION`, a command `--help` does not list, MUST answer one request per line
on standard input with one answer per line on standard output, in order, each a JSON object
on one UTF-8 line, until standard input closes, then exit 0. Each request names an `op`, a
`root` directory and a `path` in it, read with the configuration and schemas under `root`
as `check` reads them (opened once per root). `query` (`sql`, `declared`) answers as the
`sqlty-wasm` `query` op in the Go language with that file's `types` overrides, plus
`warnings`, what the configuration and schemas could not read; `severities` answers every
rule's severity by name, the file's `[[functions]]` (`import_path`, `query_param`) and
`warnings`; `suppress` (`comments`, `found`) answers what the file's `sqlty: ignore`
comments suppress (`r[hosts.go.suppression]`). An invalid request MUST answer
`{"error": ...}` and keep serving, and a panic while answering MUST answer an error carrying
the crash report link (`r[core.panics]`) and keep serving. When VERSION is not the
executable's own version it MUST print `sqlty VERSION needed, this is sqlty OWN` to
standard error and exit 2 before reading a request.
Status: planned (plans/2026-12-12-go-vet-service.md)
