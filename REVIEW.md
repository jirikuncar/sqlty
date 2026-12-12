# Review instructions

Rules for reviewing a SQLTy change, applied by the [`review`](.claude/skills/review/SKILL.md)
skill. The gates in [AGENTS.md](AGENTS.md#code) already ran: report only what they cannot
judge, and name the gate that would have caught each finding.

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
- Hosts disagreeing: CLI, `sqlty server`, the playground and VS Code web giving different
  diagnostics, fixes or types for the same file and settings.
- A breach of [spec/perf.md](spec/perf.md).
- Behavior `spec/` does not state, or a requirement left contradicting the change.
- A weakened guard: coverage gate, no-exec harness, a lint, an mdtest assertion, a skipped,
  xfailed or deleted test, a raised `scripts/*-baseline.txt` count, `.jscpd.json` loosened.
- Build output (`rust/target*`, `.so`, wasm, `*.snap.new`) or secrets in the diff.
- Behavior added in `go/`, `npm/`, `editors/` or the playground that another host needs
  too: it belongs in the engine ([adr/0024](adr/0024-host-code-stays-minimal.md)).
- An `Any`, `any` or hiding `cast` whose [adr/0023](adr/0023-explicit-any.md) row names a
  fixable gap.
- Code that makes the next change harder: a special-case branch standing for a missing
  variant, a function that no longer fits its name or module.

Everything else is a Nit.

## Correctness

- **Inputs.** Unparsable or partial source, empty strings, surrogates, non-UTF-8, CRLF,
  tabs and non-ASCII before a span (columns count characters), nested and triple-quoted
  f-/t-strings, deep nesting, huge files, `SQL[...]` behind aliases and re-exports, every
  dialect the path claims.
- **Panics.** Only `check::module` turns a panic into `internal-error`. In `sqlty server` a
  panic in completion or hover ends the server; wasm32 traps.
- **Parity.** A behavior change reaches every host that runs it: `sqlty-cli`,
  `sqlty-project`, `sqlty-lsp`, `sqlty-wasm`, `sqlty-ffi` and `go/`, `editors/vscode`, the
  playground settings. A deliberate difference is listed in the plan.
- **CPython.** Rebuilt Python text matches `ast.unparse` and the interpreter, including
  `LEGACY_FIELD_TEXT` across 3.12 to 3.15. Test against the interpreter.
- **Determinism.** Output does not depend on module order, thread count or test order.
- **Concurrency.** No deadlock after `fork`, no 2 MiB parser stacks, no completion request
  waiting on a check other than a buffer's first.
- **Fixes.** A fix edits only what its rule names, keeps the file parsable, and a second
  `--fix` changes nothing.
- **Database types.** A new or changed inference rule cites the vendor documentation of
  the version and is checked against a real engine where one is available.
- **Structure.** Match on parsed structure or typed data, not formatted text or error
  messages; no catch-all arm hiding new variants.

## Tests

- A bug fix has a test that fails without it.
- Tests follow [writing-tests](.claude/rules/writing-tests.md).
- A regenerated snapshot (`inline-snapshot`, `make update-mdtest`) is the right answer.

## Change

- A performance claim, or a change on a check path, comes with `make bench-ab` or
  `bench-rust` numbers against the merge base and identical output.
- A new per-item field, allocation, clone, regex or lock on a check path is measured.
- Work per query that could run once per file or schema, or a cache keyed by address.
- A feature or row of a `docs/vs-*.md` page changed by the diff updates that page.
- New API is in `sqlty.core.__all__` and `docs/reference/python-api.md`; new config keys in
  `KEY_DOCS`, the playground and VS Code settings; `make generate-docs` is current.
- A new lint rule has a page in `docs/reference/rules/` and is on by default
  ([CONTRIBUTING.md](CONTRIBUTING.md#lint-rule-defaults)), or its page says why not.
- A JSON answer leaves out a key it has no value for, unless `spec/` names the `null`.

## Do not report

- What a passing gate enforces.
- Lockfiles and generated expectations, unless they contradict the change.
- `plans/2026-02-13-future.md`.
- Speculation you did not run: run it or mark it Unverified.

## Limits

At most five Nits per review; count the rest. After the first review of a pull request,
report Important findings only.
