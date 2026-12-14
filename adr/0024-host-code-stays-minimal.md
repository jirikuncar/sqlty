# 0024. Language-specific code stays minimal

Status: Accepted (recorded 2026-12-08)

## Context

SQLTy runs in several hosts: the CLI and `sqlty server` (Rust), the Python extension, the WebAssembly engine behind the docs playground, VS Code web and the ESLint plugin, and the Go module through `sqlty service`. Logic written in one host's language helps only that host: the playground, the language server and the next host would each need their own copy, and the copies drift. The Go analyzer kept its own SQL-to-Go type tables and the ESLint plugin composed SQL from templates, judged driver values and wrote row types in JavaScript; both moved into the engine.

## Decisions

- Logic lives in the Rust engine (`sqlty-sql`, `sqlty-python`, `sqlty-lsp`) and reaches hosts through `sqlty-wasm` and `sqlty service`. This covers SQL and type mapping, placeholders, offsets between a query and its source, severities and diagnostics. [rust/crates/sqlty-wasm/src/lib.rs](https://github.com/jirikuncar/sqlty/blob/0b3df47/rust/crates/sqlty-wasm/src/lib.rs)
- Go (`go/`) and TypeScript or JavaScript (`npm/`, `editors/`, `docs/assets/playground/`) keep only what needs that language: reading its syntax and type information (`go/types`, the TypeScript checker), the typing surface users write against (`sqlty.SQL[R, P]`, the `.d.ts` files), editor and runtime glue, and one call to the engine. [go/analyzer](https://github.com/jirikuncar/sqlty/tree/0b3df47/go/analyzer), [npm/eslint-plugin/index.js](https://github.com/jirikuncar/sqlty/blob/0b3df47/npm/eslint-plugin/index.js)
- A host asks the engine with what its language found (a template's texts and value types, a struct's fields) and gets answers it can report as they are: source offsets, the types of its language, messages. It does not post-process them with rules of its own.
- No line-count gate: review judges each addition, since a new host feature often needs some glue and a count cannot tell glue from logic.

## Consequences

A change to a check lands once and every host gets it, which keeps hosts in agreement (REVIEW.md "Parity"). The engine's `query` answer gives each column and parameter the types of the asking host's language under the same keys (`type`, `types`), mapped in the engine from language-neutral kinds; no key is named for a language. Its tests cover what host tests used to. A host feature that needs new logic starts with an engine op.
