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
SQLTy cannot type MUST be `warn`. A new rule MUST ship on; a rule that ships off (`ignore`)
MUST say on its page why: the rule or workflow it conflicts with, a house style or
deployment choice the team makes, or input SQLTy cannot see or would misjudge
([CONTRIBUTING.md](../CONTRIBUTING.md#lint-rule-defaults)).
Verified by: tests/test_docs.py::test_a_rule_that_ships_off_says_why

r[diagnostics.rules.schema-needed]
Name rules other than `unsupported-syntax`, `duplicate-alias` and `rejected-query` MUST be
judged only when a schema is configured, and tables, columns and ambiguity only in the
`postgres`, `mysql`, `sqlite`, `mariadb` and `cockroachdb` dialects.
Verified by: tests/mdtest/check/names/schema_less_and_dialects.md, tests/mdtest/mariadb/mariadb.md, tests/mdtest/cockroachdb/cockroachdb.md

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

r[diagnostics.tenant-scope.views]
`tenant-scope` MUST judge a view's body as it judges a CTE's, and report a tenant table the
body leaves unpinned where it can be fixed. When the view returns the tenant key, each
`SELECT`, `UPDATE`, `DELETE` or `MERGE` that uses the view without pinning that column MUST be
reported once per key it leaves unpinned, naming a table, the view and the view's column. When no query can pin the key
through the view (it does not return the key, or its rows depend on other tenants' rows, as
for a CTE), the view's `CREATE VIEW` in the schema MUST be reported once per table and the queries that
use it MUST NOT be. A view of a view carries what the inner one leaves unpinned. A view
altered since, or whose table or its columns were renamed since, is not judged. Every host
MUST report the queries; the view's own finding is reported where `tenant-policy` is.
Verified by: tests/mdtest/check/tenant_scope.md, docs/reference/rules/tenant-scope.md

r[diagnostics.tenant-scope.session]
`tenant-scope` MUST read a session value (`current_setting(...)`, `current_user`, `session_user`
or a function of `session-functions`, as `tenant-policy` reads one) as it reads a parameter:
compared with a tenant key it pins the key, in a query and in a view's body, and a write may
set the key from it. In the body of a materialized view, or of a view it reads, it MUST NOT
pin the key for that materialized view, because the rows are those of the session that
refreshed it.
Verified by: tests/mdtest/check/tenant_scope.md, docs/reference/rules/tenant-scope.md

r[diagnostics.tenant-scope.views.cost]
Each view's body MUST be judged at most once per schema load, once more when the schema has a
materialized view, and not at all without a tenant key, so a query pays for a view what it pays for a CTE already judged (`r[perf.sql]`), and
load time stays linear in the number of views (`r[perf.linear]`).
Verified by: rust/crates/sqlty-sql/tests/scaling.rs::work_grows_linearly_with_the_parts_of_a_query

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
snapshots, or a schema file or directory (forward only, judging no migration). A revision is checked out in a
temporary worktree named like the repository, so module names resolve as in the checkout. A snapshot MUST record `migrations` as well as `schema`; one that
records none judges no migration.
Verified by: tests/e2e/test_breaking_e2e.py, docs/guide/breaking-changes.md, rust/crates/sqlty-cli/tests/native.rs::a_snapshot_without_migrations_judges_none

r[diagnostics.migrations]
Only `sqlty breaking` MUST run the Migration, Schema style and Security rules, on the files
of `migrations` in order, judging only the statements the baseline's `migrations` lack.
Each statement is judged against the baseline's `migrations` with the earlier statements
applied, never against `schema`; a table they never create counts as existing. A baseline
without `migrations` judges nothing. Without `migrations` no statement is judged, and
`breaking` MUST say so once for a PostgreSQL schema unless `--quiet`. The rules state
PostgreSQL's locks, so migrations of another dialect, `cockroachdb` included, MUST NOT be
judged. `breaking --fix` MUST
apply only their fixes.
Verified by: rust/crates/sqlty-cli/tests/native.rs::a_split_dump_in_schema_is_not_judged_next_to_migrations, rust/crates/sqlty-cli/tests/native.rs::new_migrations_are_judged_without_the_schema, rust/crates/sqlty-cli/tests/native.rs::a_schema_file_baseline_judges_no_migration, rust/crates/sqlty-cli/tests/native.rs::a_schema_without_migrations_is_never_judged, rust/crates/sqlty-cli/tests/native.rs::migrations_of_another_dialect_are_not_judged, tests/mdtest/check/migrations/locking.md, tests/mdtest/check/migrations/constraints.md, tests/mdtest/check/migrations/backfills.md, tests/mdtest/check/migrations/enums.md, tests/mdtest/check/migrations/schema_style.md, tests/mdtest/check/migrations/security.md, tests/mdtest/check/migrations/dynamic_execute.md, docs/migration-safety.md

r[diagnostics.migrations.default-volatility]
When a migration adds a column with a `DEFAULT` to a table that has rows, each function the
default calls MUST be classified as volatile, non-volatile (immutable or stable) or
unclassified, by the first of these that names it, in the order PostgreSQL resolves names. SQL
syntax that is not a `pg_proc` function (`COALESCE`, `NULLIF`, `GREATEST`, `LEAST`,
`CURRENT_DATE`, `CURRENT_TIME`, `CURRENT_TIMESTAMP`, `LOCALTIME`, `LOCALTIMESTAMP`, with or
without a precision, `CURRENT_USER`, `SESSION_USER`, `CURRENT_ROLE`, `USER`,
`CURRENT_CATALOG`, `CURRENT_SCHEMA`, `ROW`, the SQL/JSON constructors and queries `JSON`, `JSON_ARRAY`,
`JSON_SCALAR`, `JSON_SERIALIZE`, `JSON_EXISTS`, `JSON_QUERY`, `JSON_VALUE`, and the SQL/XML
`XMLCONCAT`, `XMLELEMENT`, `XMLFOREST`, `XMLPARSE`, `XMLPI`, `XMLROOT`, `XMLSERIALIZE`) is
non-volatile. A built-in (unqualified or `pg_catalog.`) is volatile when `pg_proc.dat` of
the newest PostgreSQL release marks every overload that takes the call's number of arguments
VOLATILE, non-volatile when it marks none of them. A function an earlier statement of
`migrations`, the baseline's included, creates, its name compared as the migration rules compare table
names (`public.` dropped, `search_path` not followed), has the volatility of the last
`CREATE [OR REPLACE] FUNCTION` of that name: volatile unless declared `IMMUTABLE` or `STABLE`,
except that an SQL-language one (`LANGUAGE sql` or `'sql'`, or a `RETURN` or `BEGIN ATOMIC`
body) not declared so is unclassified, because PostgreSQL may inline it and judge its body. A
function of `uuid-ossp` or `pgcrypto`, in any schema, has the volatility its extension declares.
Any other function is unclassified.
Verified by: tests/mdtest/check/migrations/default_volatility.md

r[diagnostics.migrations.default-volatility.report]
`table-rewrite` MUST report a new column's default that calls a volatile function
(`r[diagnostics.migrations.default-volatility]`). Otherwise `unknown-default-volatility` MUST
report one that calls an unclassified function, naming the first in source order. A default
whose functions are all non-volatile, `ALTER COLUMN ... SET DEFAULT`, and a column added to a
table created earlier in the migrations MUST NOT be reported.
Verified by: tests/mdtest/check/migrations/default_volatility.md, docs/reference/rules/unknown-default-volatility.md, docs/reference/rules/table-rewrite.md

r[diagnostics.migrations.dynamic-execute]
`dynamic-execute` MUST report a new `CREATE FUNCTION` or `CREATE PROCEDURE` in
`LANGUAGE plpgsql`, once per input parameter (`IN`, `INOUT`, `VARIADIC`) of a text type
(`text`, `varchar`, `char`, `bpchar`, `name`, `citext`, or an array of one) whose value can reach
(`r[diagnostics.migrations.dynamic-execute.flow]`) the SQL of an `EXECUTE` unquoted: `EXECUTE`,
`RETURN QUERY EXECUTE`, `FOR ... IN EXECUTE` or `OPEN ... FOR EXECUTE`, never its `USING`.
Verified by: tests/mdtest/check/migrations/dynamic_execute.md, docs/reference/rules/dynamic-execute.md, rust/crates/sqlty-sql/tests/dynamic_execute.rs

r[diagnostics.migrations.dynamic-execute.flow]
A parameter's value MUST be followed through `||`, `COLLATE`, a cast to a text type, a
subscript, `ARRAY[...]`, the results of `CASE`, the format string of `format` and, when that is
constant, its `%s` arguments, `concat`, `concat_ws`, `coalesce`, `lower`, `upper`, `trim`,
`btrim`, `ltrim`, `rtrim`, `substr`, `substring`, `left`, `right`, `array_to_string`, the first
argument of `nullif`, the first and third of `replace`, and into a variable by `:=`, `=`,
`DEFAULT`, `ALIAS FOR`, `FOREACH ... IN ARRAY` and a `SELECT ... INTO` of one value without a
`FROM`. It ends at a variable or parameter declared of another type, `%TYPE` included, and at
any other expression, so at `quote_ident`, `quote_literal`,
`quote_nullable`, `%I`, `%L` and `::regclass`. An assignment, another `INTO` and a `FOR` target
replace what the variable held. After an `IF`, `CASE`, loop or exception handler a variable
holds what it held before or what any branch left in it; a declared variable ends with its
block. Nothing is reported for what is not followed: a value one pass of a loop leaves for the
next, one overwritten later in the branch that an `EXIT` or an exception leaves early, a check that raises before the `EXECUTE`, a `VARIADIC` argument, an assignment to an
element or a field, a body that is not `$$...$$` or `'...'`, an expression with more than 1,000
punctuation characters, and what follows blocks nested over 100 deep. The cost MUST be linear
in the size of the function.
Verified by: tests/mdtest/check/migrations/dynamic_execute.md, docs/reference/rules/dynamic-execute.md, rust/crates/sqlty-sql/tests/dynamic_execute.rs

r[diagnostics.migrations.locks]
A diagnostic of `missing-concurrently`, `table-rewrite`, `constraint-scan`,
`missing-lock-timeout`, `multi-table-lock`, `locked-backfill` or `unknown-default-volatility` MUST start with the locks it
is about, each as "MODE lock on `relation` blocks WHAT", then say what the statement does
under them and the fix. MODE is the strictest PostgreSQL lock the statement takes on that
relation (`ALTER TABLE` takes the strictest of its subcommands). WHAT summarizes which
queries of the table the mode conflicts with: `reads and writes` (ACCESS EXCLUSIVE),
``writes and `SELECT ... FOR UPDATE/SHARE` `` (EXCLUSIVE), `writes` (SHARE ROW EXCLUSIVE,
SHARE). Only locks that block writes are named, so SHARE UPDATE EXCLUSIVE (the parent of
`ATTACH PARTITION`, `VALIDATE CONSTRAINT`) never is. The relations are the ones the
statement names, a foreign key's referenced table, the partition and default partition an
attach or a new partition scans, and the table of a dropped index. Relations under the same
mode are joined with `and` in the order they are named or locked; modes are separated by
`, `, strictest first. `REINDEX INDEX` names the index with WHAT `reads and writes of
`table`` (the planner locks every index of a table it plans for), `REINDEX TABLE` names
`the indexes of `table``, `REINDEX SCHEMA` and `REINDEX SYSTEM` name `the indexes of every
table in `schema`` (`pg_catalog` for `SYSTEM`), `REINDEX DATABASE` names `the indexes of every
table`, and a statement over the whole database (`VACUUM FULL`, `CLUSTER`, `REPACK` without a
table) names `every table`. `REPACK (CONCURRENTLY)` takes ACCESS EXCLUSIVE to swap the files at
its end, so it names that. `missing-lock-timeout` reports only a statement that takes a lock
named here. A rule about locks the transaction already holds (`multi-table-lock`,
`locked-backfill`, `constraint-scan` of a validation) names the strictest lock held on each
relation of the tables it is about, an index lock as `REINDEX INDEX` names it, and
`multi-table-lock` the new table's too. The
modes and their WHAT MUST come from one table in the engine, so every host reports the same
words (`r[hosts.parity]`).
Verified by: tests/mdtest/check/migrations/lock_modes.md, docs/reference/rules/missing-concurrently.md, docs/reference/rules/table-rewrite.md, docs/reference/rules/constraint-scan.md, docs/reference/rules/missing-lock-timeout.md, docs/reference/rules/multi-table-lock.md, docs/reference/rules/locked-backfill.md, tests/mdtest/check/migrations/default_volatility.md, docs/reference/rules/unknown-default-volatility.md
