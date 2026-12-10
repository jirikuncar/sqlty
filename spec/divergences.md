# Divergences

Where code, docs or records disagree with the specification on main `ca8cb16`. Each entry
names the requirements it affects, what the specification says, what is true today, and
how it closes. A change that closes one deletes its entry and the `Status: divergent` lines
that cite it.

| Id | Requirements | Kind | Closes with |
|----|--------------|------|-------------|
| D2 | `sql.dialect.tiers` | stale docs | docs fix |
| D3 | `core.engine`, `hosts.minimal`, `hosts.answers` | code | an engine judgment of declared Go rows and parameters |
| D4 | `core.engine`, `hosts.minimal`, `hosts.answers` | code | the variant merge in the engine |
| D5 | `hosts.answers.language-neutral` | record and code | one `type` field per answer, ADR amendment |
| D6 | `hosts.parity` | code | TypeScript reports Row type rules, not `row-type` |
| D7 | `diagnostics.rules.severity` | docs | rule page, CONTRIBUTING.md and REVIEW.md wording |
| D8 | `diagnostics.suppression` | stale record | ADR fix |
| D9 | `hosts.python.source.cpython` | code | parse at the configured version, unsupported syntax unparsed |
| D10 | `hosts.python.source.version` | code | version ranges for standard-library classes |

## D2. Dialect tiers and the engine page

Spec: DuckDB has a specified type mapping and function catalog (`r[sql.dialect.tiers]`).
[docs/reference/engine.md](../docs/reference/engine.md) says only PostgreSQL, MySQL and
SQLite are specified and the rest best effort, while
[types.md](../docs/reference/types.md) checks DuckDB with `tests/test_duckdb_types.py`.
The same page says Python resolves row types for `check`; they are read in Rust
(`rust/crates/sqlty-python/src/types/`), and `src/sqlty` holds no resolver. Close: update
`engine.md`.

## D3. Go judges row types and parameters

Spec: placeholders and diagnostics live in the engine (`r[hosts.minimal]`,
`r[core.engine]`). The engine answers Go types per column and parameter, but
`go/analyzer/analyzer.go` writes its own diagnostics, messages and fixes for rows, fields,
composites and parameters (`checkRow`, `checkField`, `checkComposite`, `checkParams`:
`column-type-mismatch`, `nullable-mismatch`, `redundant-optional`), and the placeholder
checks of sqlx calls (`placeholders`, `::` in `checkCall`). Close: send the declared row
and parameters with the query and judge them in the engine.

## D4. The ESLint plugin merges variant answers

Spec: hosts report answers as they are (`r[hosts.answers]`). `npm/eslint-plugin/index.js`
checks each variant of a template and merges the answers itself: it removes duplicates,
drops `row-type` when the variants disagree, and turns a missing row type into a fix or a
suggestion by `enforceType`. Close: send the variants in one request and merge them in the
engine.

## D5. Per-language fields in engine answers

Spec: answers hold language-neutral kinds, never a field per host language
(`r[hosts.answers.language-neutral]`). The `query` answer of `sqlty-wasm` sets
`typescript` on each column and parameter for TypeScript and `python_type` on every
column (`rust/crates/sqlty-wasm/src/lib.rs`, published in `npm/wasm/index.d.ts`), while Go
columns answer `type`; the Consequences of
[adr/0024](../adr/0024-host-code-stays-minimal.md) expect answers to grow per-language
fields (`typescript`, `go`). Close: answer each host's type as `type`, drop `python_type`,
and amend ADR 0024.

## D6. One row type mismatch, three rule names

Spec: hosts report the same rule for the same mismatch (`r[hosts.parity]`).
`tests/hosts.test.mjs` asserts that `SELECT home FROM contacts` with a wrong row type is
`narrow-type` in Python, `row-type` in TypeScript (not a documented rule) and
`column-type-mismatch` in Go. Decided 2026-12-08: the rule follows the kind of
declaration (`r[hosts.parity]`), so Python and Go already agree and TypeScript type
arguments report `column-type-mismatch` and the other Row type rules instead of
`row-type`. Close: change the ESLint answer and the test.

## D7. `dynamic-query` ships off without a reason

Spec: a rule that ships off says on its page why (`r[diagnostics.rules.severity]`).
`docs/reference/rules/dynamic-query.md` has default `ignore` and gives no reason. The other
24 rules that ship off give one, but most are not the "conflict with an existing rule or a
documented workflow" that [CONTRIBUTING.md](../CONTRIBUTING.md#lint-rule-defaults) and
REVIEW.md require: a house style (`prefer-text`, `domain-check`, ...), a deployment choice
(`broad-grant`, `role-password`, ...), or input sqlty cannot see or would misjudge (`leading-wildcard-like`,
`unproven-join`). Close: give `dynamic-query` a reason or turn it on, and widen the
CONTRIBUTING.md and REVIEW.md wording to the reasons the spec accepts.

## D8. Line counting in the suppression record

Spec: lines are counted as `ast` counts them, a lone `\r` included
(`r[diagnostics.suppression]`). The code does (`rust/crates/sqlty-python/src/lines.rs`),
but [adr/0009](../adr/0009-python-source-matches-cpython.md) still says suppressions count
lines at `\n` only. Close: reword the ADR bullet.

## D9. Every Python version's syntax is read at any `python-version`

Spec: source is read as CPython's `ast.parse` at the configured version reads it, and
syntax that version lacks leaves the module unparsed (`r[hosts.python.source.cpython]`).
`Source::new` (`rust/crates/sqlty-python/src/types/symbols.rs`) parses with ruff's default
target and ignores the version, so with `python-version = "3.12"` a t-string is still
wrapped as `SQLTemplate[T]` (every mdtest in `tests/mdtest/rewrite/templates.md` passes at
3.12). ruff's parser reports such syntax when given the version
(`ParseOptions::with_target_version`, `Parsed::unsupported_syntax_errors`). Close: parse
with the configured version and treat a module with an unsupported-syntax error as
unparsed.

## D10. Standard-library classes resolve at every version

Spec: names resolve against the configured version's standard library
(`r[hosts.python.source.version]`). `stdlib_table.rs` keeps the versions of modules only
(typeshed `VERSIONS`), so a class typeshed guards with `sys.version_info`, such as
`warnings.deprecated` (3.13) at 3.12, still resolves (`tests/mdtest/types/resolution.md`, section
before "Python version"). Close: generate class version ranges from typeshed's
`sys.version_info` guards in `scripts/generate_stdlib_types.py`.
