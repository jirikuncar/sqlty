# Diagnostics, rules and fixes

## Diagnostics

r[diagnostics.shape]
A diagnostic MUST carry its file, line, rule, severity, message, the span it underlines,
its fix (possibly empty) and its related locations. The span MUST underline what the
message names.
Verified by: tests/test_core_invariants.py::test_diagnostics_underline_their_subject, tests/mdtest/check/line_numbers.md

r[diagnostics.output]
`check` MUST print diagnostics as `concise`, `full`, `json`, `github`, `sarif` (2.1.0) or
`gitlab`, the same diagnostics in every format. JSON output is two-space indented ASCII
with a trailing newline.
Verified by: rust/crates/sqlty-cli/tests/cli.rs, tests/test_cli.py

r[diagnostics.explain]
`check --explain` MUST print, under a type diagnostic, the inference rule behind each
column's type and nullability, with its reference, documentation link (`r[sql.docs-version]`)
and reasoning; without `--explain`
recording rules MUST cost nothing.
Verified by: tests/mdtest/type_inference/inference_rules.md

## Rules

r[diagnostics.rules.pages]
A lint rule's name, group, default severity, fixability and summary MUST be written once,
in the front matter of `docs/reference/rules/<name>.md`; `sqlty-rules` generates the
engine's and Python's rule lists from the pages, and the page is what `sqlty rule NAME`
prints. Each page is normative: it states what the rule reports, with mdtest examples.
Verified by: tests/test_docs.py, rust/crates/sqlty-rules/tests

r[diagnostics.rules.groups]
Every rule MUST belong to one group: `row-type`, `query`, `names`, `rewrite`, `params`,
`migration`, `schema-style`, `security`, `suppression` or `internal`
([rules reference](../docs/reference/rules.md#rule-groups)). `schema-style` and `security`
MUST be settable as a whole (`schema-style = "warn"`).
Verified by: tests/mdtest/check/lint_rules.md, tests/mdtest/check/security_queries.md

r[diagnostics.rules.severity]
SQL the database rejects, and code that fails at run time, MUST be `error` by default; SQL
sqlty cannot type MUST be `warn`. A new rule MUST ship on; a rule that ships off (`ignore`)
MUST say on its page why: the rule or workflow it conflicts with, a house style or
deployment choice the team makes, or input sqlty cannot see or would misjudge
([CONTRIBUTING.md](../CONTRIBUTING.md#lint-rule-defaults)).
Verified by: tests/test_docs.py::test_a_rule_that_ships_off_says_why

r[diagnostics.rules.schema-needed]
Name rules other than `unsupported-syntax`, `duplicate-alias` and `rejected-query` MUST be
judged only when a schema is configured, and tables, columns and ambiguity only in the
`postgres`, `mysql` and `sqlite` dialects.
Verified by: tests/mdtest/check/names/schema_less_and_dialects.md

r[diagnostics.rules.no-guess]
A suggestion or fix MUST be offered only when it is unambiguous: a tie between candidate
names offers none ([adr/0014](../adr/0014-diagnostics-rules-and-fixes.md)).
Verified by: tests/test_name_rules.py

r[diagnostics.rules.untyped-complete]
With the first six Name rules enabled and a schema configured, a result column MUST NOT
be left untyped without a diagnostic that says why.
Verified by: tests/mdtest/check/names/tables_and_columns.md, tests/mdtest/check/names/functions_and_types.md, tests/test_core_invariants.py::test_sum_of_an_unknown_schema_column_is_untyped

r[diagnostics.severity.config]
Severity MUST resolve, later winning: the rule's default, `[rules]` (a group key such as
`schema-style` included), every matching `[[overrides]]` entry in order, then `-c rules.X`
and `--error`/`--warn`/`--ignore`. Overrides change severities only. An unknown rule or
severity is a configuration error (exit 2) that suggests the closest name.
Verified by: tests/test_rule_overrides.py, tests/mdtest/check/lint_rules.md, rust/crates/sqlty-project/tests/flags.rs

## Suppression and baselines

r[diagnostics.suppression]
`# sqlty: ignore[rule, ...]` in Python MUST suppress the named rules on its line only.
Lines MUST be counted as `ast` counts them (`\n`, `\r\n` and a lone `\r`) in diagnostics,
suppressions, CLI output and language server positions alike. In SQL files and migrations, `-- sqlty: ignore[rule, ...]` MUST suppress
them for the statement whose first line it is on, or that it stands alone above; Go reads
`// sqlty: ignore[rule, ...]` on its line (`r[hosts.go.suppression]`). A comment that suppresses nothing MUST be
reported as `unused-ignore`. `--add-ignore` MUST write one comment per diagnostic line,
merged into an existing one.
Verified by: tests/mdtest/check/inline_suppression.md, tests/mdtest/check/unused_ignore.md, tests/test_rust_suppress.py, docs/reference/rules/disable-trigger-all.md

r[diagnostics.baseline]
With a baseline file, `check` MUST report only diagnostics the baseline does not hold, and
`--update-baseline` MUST rewrite it with every current diagnostic.
Verified by: rust/crates/sqlty-cli/tests/cli/baseline.md

## Fixes

r[diagnostics.fix.scope]
A fix MUST edit only what its rule names, keep the file parsable, and carry the imports its
new names need, so that one fix applied alone leaves working code.
Verified by: tests/test_core_invariants.py::test_each_fix_stands_alone, tests/mdtest/check/fix.md

r[diagnostics.fix.idempotent]
After `check --fix`, a second `check --fix` MUST change nothing and no fixable diagnostic
MUST remain. A suppressed diagnostic MUST NOT be fixed.
Verified by: tests/test_core_invariants.py::test_fix_leaves_nothing_stale, tests/mdtest/check/fix_suppressed.md

## Exit codes

r[diagnostics.exit]
`check` MUST exit 1 when any diagnostic has severity `error`, 0 otherwise; `--exit-zero`
always exits 0 and `--error-on-warning` exits 1 on any `warn`. Usage and configuration
errors, non-UTF-8 files and internal errors exit 2; `check --watch` stopped by Ctrl+C exits
130.
Verified by: rust/crates/sqlty-cli/tests/cli.rs

## Schema changes

r[diagnostics.breaking.directions]
`sqlty breaking` MUST check the queries of `--against` on the schema of `--head`
(backward) and the queries of `--head` on the schema of `--against` (forward), reporting
only diagnostics that are new compared with each side's own schema.
Verified by: docs/guide/breaking-changes.md, tests/mdtest/check/breaking_severities.md, tests/e2e/test_breaking_e2e.py

r[diagnostics.breaking.baselines]
`--against` MUST accept a git revision, a snapshot written by `--save`, a directory of
snapshots, or a schema file or directory (forward only). A revision is checked out in a
temporary worktree named like the repository, so module names resolve as in the checkout.
Verified by: tests/e2e/test_breaking_e2e.py, docs/guide/breaking-changes.md

r[diagnostics.migrations]
The Migration, Schema style and Security rules MUST judge only the statements a migration
adds compared with the baseline schema, and `breaking --fix` MUST apply only their fixes.
Verified by: tests/mdtest/check/migrations/locking.md, tests/mdtest/check/migrations/constraints.md, tests/mdtest/check/migrations/backfills.md, tests/mdtest/check/migrations/enums.md, tests/mdtest/check/migrations/schema_style.md, tests/mdtest/check/migrations/security.md, docs/migration-safety.md

r[diagnostics.migrations.fixes]
A Migration rule MUST offer a fix exactly where the safe statement follows from the reported
one and the schema alone, as the `diagnostics.migrations.fixes.*` requirements list. Each
fix MUST keep the case of the statement's keywords and the indentation of its first line,
end every statement it touches or adds with `;`, and leave the fixed migration with no
finding its rules did not report before. The `CONCURRENTLY` and `constraint-scan` fixes
MUST NOT be offered for a statement in a transaction block, as
`concurrently-in-transaction` tracks it.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.concurrently]
`missing-concurrently` MUST add `CONCURRENTLY` to `CREATE INDEX`, and to a `DROP INDEX` of
one index without `CASCADE` on a table that is not partitioned.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.if-not-exists]
`concurrent-index-if-not-exists`, and `missing-concurrently` on `CREATE INDEX IF NOT
EXISTS`, MUST remove `IF NOT EXISTS` and put `DROP INDEX CONCURRENTLY IF EXISTS` of the
index, qualified as its table is, on a line of its own before the statement; not when the
baseline or an earlier statement defines an index of that name.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.not-valid]
`constraint-scan` MUST add `NOT VALID` to a named `FOREIGN KEY` or `CHECK` constraint of
`ALTER TABLE` on a table that is not partitioned, and put `ALTER TABLE ... VALIDATE
CONSTRAINT` of it on a line of its own after the statement.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.lock-timeout]
`missing-lock-timeout` MUST offer a fix only when its `max` is set: a new
`SET lock_timeout` above `max` gets `max` as its value; otherwise
`SET lock_timeout = '<max>';` goes on a line of its own before the reported statement,
above any line another fix puts there.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.truncate]
`truncate-cascade` MUST replace `CASCADE` with the tables it also empties, breadth-first
along the foreign keys that reference the named tables, each level in the order the schema
declares the keys; not when the schema does not define a table it names.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.no-fix]
The page of every Migration rule without a fix MUST say why under "How to fix".
Status: planned (plans/2026-12-11-migration-lock-fixes.md)
