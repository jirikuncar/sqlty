# Quick fixes for sqruff findings

Requirement: `r[diagnostics.fix.sqruff]`. Keeps `r[diagnostics.fix.scope]`,
`r[diagnostics.fix.idempotent]` and `r[editor.lsp.features]`.

On main 67845c1 every `sqruff` finding has an empty fix (`check::push_sqruff`), and
`check --fix` never runs sqruff, although sqruff fixes most of its core rules (`AL05`,
`ST08`, `CV01`, `CP01`, ...).

## Design

- `sqlty_format::Finding` gains `fix: Vec<Edit>` in source offsets; `check::Lint` carries it
  into `Diagnostic.fix`. The language server, VS Code and the playground already turn
  `Diagnostic.fix` into quick fixes, so they need no change.
- In `lint_with`, for each sqruff rule with a fixable violation in a query, one more sqruff
  run in fix mode with a linter restricted to that rule (cached per dialect, project and
  rule, like the lint linter) gives `LintedFile::source_patches()`. Each patch goes to the
  finding of that rule whose span it touches; a patch touching none or several makes every
  finding of the rule in the query carry every patch.
- A patch is mapped with `QueryAt::source_offset`. The fix is dropped when a patch touches a
  placeholder, or when the edited source, read again with `Queries`, does not give sqruff's
  fixed query.
- `sqlty_format::fix_source` applies the fixes of unsuppressed findings, repeating until
  none is left (at most 8 passes, as `fixer::fix_source`). `module::fix` (CLI `check --fix`,
  server fix-all), the wasm `fixed` answer and `sqlty.core.fix_module` call it after the
  sqlty fixes when the `sqruff` rule is on.
- `docs/reference/rules/sqruff.md`: `fixable: true`, and "How to fix" says
  `sqlty check --fix` and the editor apply sqruff's fix where it has one.

## mdtests

`tests/mdtest/check/sqruff.md`, under the existing `sqruff = "warn"` setup:

````markdown
## Fixes

`sqlty check --fix` applies sqruff's fix to each finding that has one; a suppressed query
is left alone, and a fix next to a placeholder or an escape sequence keeps them.

```python
a = "--sql\nSELECT u.id FROM users AS u JOIN orders AS o ON true"
b = """--sql
SELECT DISTINCT(id) FROM t WHERE id <> 1 AND id != 2 AND x = %s"""
c = "--sql\nSELECT 'a\\b' AS s, name FROM users u"
d = "--sql\nSELECT DISTINCT(id) FROM t"  # sqlty: ignore[sqruff]
# fixed: a = "--sql\nSELECT u.id FROM users AS u JOIN orders ON true"
# fixed: b = """--sql
# fixed: SELECT DISTINCT id FROM t WHERE id <> 1 AND id <> 2 AND x = %s"""
# fixed: c = "--sql\nSELECT 'a\\b' AS s, name FROM users"
# fixed: d = "--sql\nSELECT DISTINCT(id) FROM t"  # sqlty: ignore[sqruff]
```

## A fix that cannot be written back is not offered

Quoting an identifier would end a `"`-delimited string, so that finding has no fix; in a
`'`-delimited one it has.

```toml
[tool.sqlty.rules]
sqruff = "warn"
```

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
# fixed: a = "--sql\nSELECT id FROM t"
# fixed: b = '--sql\nSELECT "id" FROM "t"'
```
````

The Rust API tests in `rust/crates/sqlty-format/tests/api.rs`
pin the per-finding split: two `AL05` findings in one query get one edit each; an edit
touching two findings is carried by both.

## Hosts

CLI (`check`, `check --fix`), `sqlty server` (diagnostics, quick fix, fix-all), the wasm
playground and VS Code web, and the Python extension (`check`, `fix_module`) all read the
same `Finding.fix`. The ESLint plugin and `sqlty-vet` do not run the `sqruff` rule.

## Budget

The rule is off by default and not part of the per-query SQL budget. A query without a
fixable finding costs nothing more. A query with one costs one sqruff fix run per fixable
rule (about one more lint of that query), so the cost stays linear in queries. Measured
with an interleaved A/B of `sqlty check` with `sqruff = "warn"` on the synthetic project
and the corpus, vs main, CPU and RSS; `make bench-ab` to confirm the default path is
unchanged.

## Out of scope

- sqruff's layout rules: `sqlty format` owns them.
- A fix for a finding sqruff does not mark fixable.

## Risks

- sqruff rule options that change fixes (`capitalisation_policy`) must come from the
  project configuration: the restricted linter copies the lint configuration and only
  narrows `rules`.
- sqruff's fix may panic on some inputs: it already runs under `catch_unwind`.

## Open questions

1. When edits cannot be split per finding, should the findings share all edits (planned),
   or carry no fix?
2. Should `sqlty.core.fix_module` (Python API) also apply sqruff fixes (planned), or only
   the CLI, server and playground?
