# Review instructions

Rules for reviewing a SQLTy change, applied by the [`review`](.claude/skills/review/SKILL.md)
skill. The gates in [AGENTS.md](AGENTS.md#code) already ran: report only what they cannot
judge; for each finding name the gate that could catch its class, or `none`.

## Important

A finding is Important when it breaks behavior users rely on:

- A wrong inferred type, or `sqlty check` missing or inventing a diagnostic.
- `rewrite` or `strip` changing string content, or `strip(rewrite(x)) != x`
  ([sql-marker](.claude/rules/sql-marker.md) has the import-line exception).
- `rewrite`, `strip` or `check --fix` not idempotent.
- A Rust panic reachable from Python input.
- The magic codec or `sqlty_magic.pth` touching a file without `# coding: sqlty`, or not
  returning the source unchanged on error; a wheel or sdist without `sqlty_magic.pth`.
- `src/sqlty/_core.pyi` out of sync with `rust/crates/sqlty-ext/src/lib.rs`.
- Hosts disagreeing on diagnostics, fixes or types for the same file and settings (see
  Parity).
- A failing gate, or a breach of [spec/perf.md](spec/perf.md).
- Behavior `spec/` does not state, or a requirement left contradicting the change.
- A weakened guard: coverage gate, no-exec harness, a lint, an mdtest assertion, a skipped,
  xfailed or deleted test, a raised `scripts/*-baseline.txt` count, `.jscpd.json` loosened.
- Build output (`rust/target*`, `.so`, wasm, `*.snap.new`) or secrets in the diff.
- Behavior added in `go/`, `npm/`, `editors/` or the playground that another host needs
  too: it belongs in the engine ([adr/0024](adr/0024-host-code-stays-minimal.md)).
- A new `Any` or `any`, or a `cast` that hides a type the code could state, unless its
  [adr/0023](adr/0023-explicit-any.md) row shows nothing else fits.
- Code that makes the next change harder: a special-case branch standing for a missing
  variant, a function that no longer fits its name or module.

Everything else is a Nit. A finding you could not reproduce is Unverified.

## Correctness

- **Inputs.** Unparsable or partial source, empty strings, surrogates, non-UTF-8, CRLF,
  tabs and non-ASCII before a span (columns count characters), nested and triple-quoted
  f-/t-strings, deep nesting, huge files, `SQL[...]` behind aliases and re-exports, every
  dialect the path claims.
- **Panics.** The CLI reports a panic as a crash; only `check::module` turns one into
  `internal-error`; in `sqlty server` it ends the server or stops checking; wasm32 traps.
- **Parity.** A behavior change reaches every host that runs it: `sqlty-cli`,
  `sqlty-project`, `sqlty-lsp`, `sqlty-wasm`, `sqlty service` and `go/`, `editors/vscode`,
  `npm/` (ESLint), the playground settings. A deliberate difference is listed in the plan.
- **CPython.** Rebuilt Python text matches `ast.unparse` and the interpreter, including
  `LEGACY_FIELD_TEXT` across 3.12 to 3.15. Test against the interpreter.
- **Determinism.** Output does not depend on module order, thread count or test order.
- **Concurrency.** No deadlock after `fork`, no 2 MiB parser stacks, no completion request
  waiting on a check other than a buffer's first.
- **Fixes.** A fix edits only what its rule names and keeps the file parsable.
- **Database types.** A new or changed inference rule follows
  [inference-rules](.claude/rules/inference-rules.md) and is checked against a real engine
  where one is available.
- **Structure.** Match on parsed structure or typed data, not formatted text or error
  messages; no catch-all arm hiding new variants.

## Tests

- Tests follow [writing-tests](.claude/rules/writing-tests.md); a bug fixed on the way has
  its own test.
- Read each regenerated snapshot (`inline-snapshot`, `make update-mdtest`): it must be the
  right answer, not only the new output.

## Change

- A change on a check path follows [performance](.claude/rules/performance.md), with
  numbers against the merge base and identical output.
- A change that adds a feature a `docs/vs-*.md` page lists as missing, or changes one of
  its rows, updates that page.
- New API is in `sqlty.core.__all__` and `docs/reference/python-api.md`; new config keys in
  `KEY_DOCS`, the playground and VS Code settings; `make generate-docs` is current.
- A new lint rule is on by default ([CONTRIBUTING.md](CONTRIBUTING.md#lint-rule-defaults)),
  or its rule page says why not.
- A JSON answer leaves out a key it has no value for, unless `spec/` names the `null`.

## Do not report

- What a passing gate enforces.
- Lockfiles and generated expectations, unless they contradict the change.
- `plans/2026-02-13-future.md`.
- Speculation: run it, or mark it Unverified.

## Limits

At most five Nits per review; count the rest. After the first review of a pull request,
report Important findings only.
