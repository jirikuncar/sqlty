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

## Drivers

A driver is a library a host's code runs queries through: psycopg, asyncpg, `sqlite3`,
SQLAlchemy or Django in Python; `database/sql`, pgx, sqlx or scany in Go; node-postgres,
postgres.js, mysql2 or better-sqlite3 in TypeScript.

r[hosts.drivers.files]
Every fact SQLTy holds about a driver MUST be declared in that driver's file,
`rust/crates/sqlty-drivers/drivers/<language>/<driver>.driver.toml`, and nowhere else: the
package, the classes and functions that run a query, which argument is the query and which
the parameters, the placeholder styles it binds, the shape it takes parameters in, what its
calls return and in which row form, the host type it reads and sends for each value kind,
and the words a message uses for it. The files are compiled into static tables at build
time, so nothing is read or parsed at run time.
Status: planned (plans/2026-12-12-driver-files.md)

r[hosts.drivers.reference]
Each driver, call and value entry MUST carry a `reference` to the driver's documentation or
source at the version the tests target, its `docs` link, the `versions` it holds for and a
one-sentence `reasoning`; the build MUST fail when one is missing, as for the inference
rules (`rust/crates/sqlty-sql/rules/README.md`).
Status: planned (plans/2026-12-12-driver-files.md)

r[hosts.drivers.behaviours]
What a driver does that a table cannot say (asyncpg sending parameters untyped, the
`psycopg.sql` composition model, sqlx reading `::` as an escaped `:`) MUST be a named
behaviour that a driver file selects and the engine implements once, so two drivers that
behave alike share the code. A driver file MUST NOT name engine functions.
Status: planned (plans/2026-12-12-driver-files.md)

r[hosts.drivers.coverage]
Each call and value entry of a driver file MUST be asserted by an mdtest or Go test data
case that names it, and the build of the tests MUST fail for an entry none asserts.
Status: planned (plans/2026-12-12-driver-files.md)

r[hosts.drivers.single-source]
No engine module or host outside `rust/crates/sqlty-drivers/drivers/` MUST name a driver's
package, class, method or host value type; a gate MUST fail when one does. Go and
TypeScript MUST obtain the compiled tables from the engine once per process and match calls
and types by them, keeping only the code that reads their language's syntax and types
(`r[hosts.minimal]`).
Status: planned (plans/2026-12-12-driver-files.md)

r[hosts.drivers.budget]
Recognising a driver call MUST cost no more than today's hand-written matching
(`r[perf.python]`, `r[perf.linear]`, `r[perf.regressions]`): a module that names no driver package MUST be skipped by one scan for
the packages the files declare, and a call MUST be matched in time independent of the number
of drivers.
Status: planned (plans/2026-12-12-driver-files.md)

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
