# Quick fixes for sqruff findings

Requirement: `r[diagnostics.fix.sqruff]`. Keeps `r[diagnostics.fix.scope]` (a fix edits only
its finding's span), `r[diagnostics.fix.idempotent]` (sqlty and sqruff fixes loop together),
`r[diagnostics.rules.no-guess]` (an unsplittable fix is not offered), `r[hosts.parity]` and
`r[editor.lsp.features]`.

On main 67845c1 every `sqruff` finding has an empty fix (`check::push_sqruff`,
`check::unparsed`), and `check --fix` never runs sqruff, although sqruff fixes most core
rules (`AL05`, `ST08`, `CV05`, `CP01`, ...).

## Design

- `sqlty_format::Finding` gains `fix: Vec<Edit>` in source offsets; `check::Lint` carries it
  into `Diagnostic.fix` in `push_sqruff` and `unparsed`. The language server, VS Code and the
  playground turn `Diagnostic.fix` into quick fixes already.
- In `lint_with`, a query with a fixable violation gets one more sqruff run, in fix mode, with
  the same cached lint linter (no new linters, no new memory). `source_patches()` are split
  by position: a patch goes to the finding whose span it touches, ends included (a
  zero-length insertion at a finding's start touches it). If any patch touches no finding or
  several, the query's findings carry no fix.
- Mapping a patch onto the source: both ends in one verbatim piece of one literal
  (`QueryAt`), none of it on a placeholder; the replacement escaped for that literal
  (`\` and its quote; `\n` in a one-line string, the file's line ending in a triple-quoted
  one; `{`/`}` doubled in an f- or t-string); a raw string that would need an escape gets no
  fix. Identical edits are deduplicated before applying.
- `sqlty_format::fix_source(source, dialect, style, project, suppressed)` applies the fixes
  of unsuppressed findings. `module::fix` loops sqlty's fixes (`fixer::fix_module`, `typed`)
  and sqruff's until neither changes the file, at most 8 rounds, so row types written by sqlty
  follow aliases sqruff changes. Callers: CLI `check --fix`, server fix-all, wasm `fixed`,
  `sqlty.core.fix_module` and `fix_source` (`r[hosts.parity]`).
- mdtest harness: the sqruff runner (`sqlty-format/tests/mdtest.rs`) takes `fixed` in sections
  where `sqruff` is on, through a new `Fix` hook next to `Lint` and `Format` in
  `rust/mdtest/python.rs`.
- `docs/reference/rules/sqruff.md`: `fixable: true`; "How to fix" says `sqlty check --fix`
  and the editor apply sqruff's fix where it has one.

## mdtests

`tests/mdtest/check/sqruff.md`, under the existing setup (`sqruff = "warn"`,
`stale-rewrite = "ignore"`; `cross-join` on `a` has no fix and does not change the output):

````markdown
## Fixes

`sqlty check --fix` applies sqruff's fix to each finding that has one; a suppressed query
is left alone, and an edit next to a placeholder or an escape sequence keeps them.

```python
a = "--sql\nSELECT u.id FROM users AS u JOIN orders AS o ON true"
b = """--sql
SELECT DISTINCT(id) FROM t WHERE a = NULL AND x = %s"""
c = "--sql\nSELECT 'a\\b' AS s, name FROM users u"
d = "--sql\nSELECT DISTINCT(id) FROM t"  # sqlty: ignore[sqruff]
# fixed: a = "--sql\nSELECT u.id FROM users AS u JOIN orders ON true"
# fixed: b = """--sql
# fixed: SELECT DISTINCT id FROM t WHERE a IS NULL AND x = %s"""
# fixed: c = "--sql\nSELECT 'a\\b' AS s, name FROM users"
# fixed: d = "--sql\nSELECT DISTINCT(id) FROM t"  # sqlty: ignore[sqruff]
```

## An edit is escaped for its string

Quoting an identifier inside a `"`-delimited string escapes the quotes; a raw string cannot,
so it keeps its finding without a fix.

`.sqruff.ini`:

```ini
[sqruff]
rules = RF06

[sqruff:rules:references.quoting]
prefer_quoted_identifiers = True
```

```python
a = "--sql\nSELECT id FROM t"
b = '--sql\nSELECT id FROM t'
c = r"""--sql
SELECT id FROM t"""
# fixed: a = "--sql\nSELECT \"id\" FROM \"t\""
# fixed: b = '--sql\nSELECT "id" FROM "t"'
# fixed: c = r"""--sql
# fixed: SELECT id FROM t"""
```
````

Rust tests: `rust/crates/sqlty-format/tests/api.rs` (two `AL05` findings in one query get one
edit each; an edit on a placeholder, across two literals, or touching two findings leaves
the query without fixes; f-string braces doubled; CRLF kept),
`rust/crates/sqlty-lsp/tests/server.rs` (quick fix offered for a `sqruff` finding),
`rust/crates/sqlty-wasm/tests/analyze.rs` (diagnostic carries the fix, `fixed` applies it).

## Other tools

- sqlfluff 3.4: each violation keeps its rule's own `LintFix`es (`SQLLintError.fixes`,
  `core/errors.py` `to_dict`), from the first lint pass, so a fix is per violation. sqruff
  0.44 drops them (`LintResult::to_linting_error` keeps only `fixable`), hence the position
  split here. Keeping them upstream in sqruff would make the split exact.
- vscode-sqlfluff: quick fixes only add `-- noqa` or exclude the rule
  (`features/providers/linter/actions/quickFix.ts`); fixing is whole-document formatting.
  The sqruff language server offers no quick fixes.
- ruff and ESLint: one fix per diagnostic; fix-all applies non-overlapping fixes and
  re-lints until stable (ruff up to 100 passes, ESLint 10), as `check --fix` does here.

## Budget

The rule is off by default and outside the per-query SQL budget. With it on, a query with a
fixable finding costs one more sqruff run with the cached linter (0.4-2 ms per run in
release, about one lint); a query without one costs nothing more. Linear in queries.
`check --fix` re-lints each round. Measured: interleaved A/B of `sqlty check` and
`check --fix` with `sqruff = "warn"` on the synthetic project and the corpus vs main (CPU,
RSS), and `make bench-ab` for the default path.

## Out of scope

- sqruff's layout rules: `sqlty format` owns them.
- A finding sqruff does not mark fixable.

## Risks

- A placeholder's stand-in (`ppp`) can steer case rules (`CP02` "consistent").
- Rules that rename (`CP02`, aliases) change result column names in some databases; the
  combined loop refreshes row types sqlty wrote, and the rule stays opt-in.
- sqruff's fix may panic: it runs under `catch_unwind`, as the lint does.
