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

r[hosts.answers]
A host MUST send the engine what its language found (template texts and value types,
struct fields, the source) and report the engine's answer as it is: source offsets, types
in the host's language, messages. It MUST NOT post-process answers with rules of its own.
Verified by: tests/hosts.test.mjs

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
Each driver's facts MUST be declared as data in one definition per driver, compiled into
static tables at build time, so no definition is read at run time: the package, the
receivers and functions that run a query, which argument is the query and which the
parameters, the placeholder styles it binds per dialect, the shape it takes parameters
in, what its calls return and in which row form, the host type it reads and sends for a
SQL type, the module whose classes compose a query from parts, and the words a message
uses for it. The runtime helpers of
`r[hosts.python.drivers.helpers]` and the project's own `[[functions]]` are not driver
definitions.
Status: planned (plans/2026-02-13-future.md, "Driver definitions")

r[hosts.drivers.reference]
Each driver, call and value entry MUST carry a `reference` to the driver's documentation or
source at the version the tests target, its `docs` link, the `versions` it holds for and a
one-sentence `reasoning`; the build MUST fail when one is missing, as for the inference
rules (`rust/crates/sqlty-sql/rules/README.md`).
Verified by: rust/crates/sqlty-drivers/tests/compiler.rs

r[hosts.drivers.behaviours]
What a driver does that a table cannot say (asyncpg sending parameters untyped, the
`psycopg.sql` composition model, sqlx reading `::` as an escaped `:`) MUST be a named
behaviour that a definition selects and the engine implements once, so two drivers that
behave alike share the code. A definition MUST NOT name engine functions.
Verified by: rust/crates/sqlty-drivers/tests/compiler.rs, rust/crates/sqlty-drivers/tests/drivers.rs

r[hosts.drivers.coverage]
The engine MUST report which call and value entries a query matched, and each entry MUST be
asserted by an mdtest, Go test data case or `sqlty-wasm` test that names it, the way
`-- rules:` asserts inference rules; a test MUST fail for an entry none asserts.
Status: planned (plans/2026-02-13-future.md, "Driver definitions")

r[hosts.drivers.single-source]
Outside the driver definitions and tests, engine and host code MUST NOT spell a driver's
package path or qualified class name (`psycopg.Connection`,
`github.com/jmoiron/sqlx`), and a gate MUST fail when it does; generated standard library
tables, playground and documentation samples, and the runtime helpers
(`r[hosts.python.drivers.helpers]`) are exempt. Go and TypeScript MUST NOT hand-write driver
facts: they match calls and types by the compiled tables, keeping only the code that reads
their language's syntax and types (`r[hosts.minimal]`).
Verified by: tests/test_check_driver_names.py, go/analyzer/analyzer_test.go

r[hosts.drivers.budget]
Matching calls by the compiled tables MUST NOT regress check time against the merge base
under `make bench-ab` (`r[perf.regressions]`), and stays linear (`r[perf.linear]`): a module
is read for driver calls only when a substring search over its text, with searchers built
once from the definitions, finds a package and a method name they declare (or
`.objects.raw(`), and a call is looked up by its method name.
Status: planned (plans/2026-02-13-future.md, "Driver definitions")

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
Verified by: rust/crates/sqlty-wasm/tests/config.rs, rust/crates/sqlty-cli/tests/service.rs

## WebAssembly

r[hosts.wasm.protocol]
`sqlty-wasm` MUST take one JSON request and return one JSON answer. Operations:
`config`, `project`, `schema`, `legend`, `compose`, `drivers`, and per source `analyze`, `complete`,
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
comments suppress (`r[hosts.go.suppression]`); `drivers`, which names no `root` or `path`,
answers as the `sqlty-wasm` `drivers` op. An invalid request MUST answer
`{"error": ...}` and keep serving, and a panic while answering MUST answer an error carrying
the crash report link (`r[core.panics]`) and keep serving. When VERSION is not the
executable's own version it MUST print `sqlty VERSION needed, this is sqlty OWN` to
standard error and exit 2 before reading a request.
Verified by: rust/crates/sqlty-cli/tests/service.rs, rust/crates/sqlty-cli/tests/native.rs::service_answers_requests_of_its_own_version_only
