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

r[diagnostics.rules.patterns]
A rule that looks at one statement, of a migration or a query, and at facts the engine knows
about it MAY be written as patterns in `rust/crates/sqlty-sql/patterns/<rule>.toml` instead of
code: `match`, the conditions `where`, `except`, `contains`, `lacks` and `when`, `message` and
`fix`. Name, group, severity,
fixability and summary stay on the rule's page (`r[diagnostics.rules.pages]`). The build
MUST compile the patterns of every rule into one matcher and MUST fail on a file whose rule
has no page, an unknown key or named condition, a wildcard that `match` does not bind, a
`fix` on a rule whose page is not `fixable`, and a pattern that an earlier one of its rule
always precedes. No pattern is read at run time, and none comes from a project's
configuration.
Verified by: rust/crates/sqlty-sql/tests/pattern_compiler.rs

r[diagnostics.rules.patterns.match]
A pattern MUST match one of these subjects, named by how `match` starts: `column`, each
column that `CREATE TABLE` or `ADD COLUMN` defines and the new type of `ALTER COLUMN ...
TYPE`; `CHECK`, each `CHECK` constraint of a table; `GRANT`, each grant, one whose roles
include `PUBLIC`, quoted or not, being a grant to `PUBLIC`; `function`, each function call
of a query, in an expression or `FROM`, without its schema; `compare`, each `=` or `<>` of a
query that has a column on one side, whichever it is; `assign`, each column that `UPDATE` or
`INSERT ... VALUES` writes; `COPY` or `SET`, each such statement of a query; those of
`r[diagnostics.rules.patterns.subjects]`; anything else,
the words of a migration statement, whether or not SQLTy can parse the rest of it. Comments
and the case of keywords MUST NOT matter, and a word in a string or a quoted name MUST NOT
match a keyword. `__x` matches one name with its schema, one expression, or one list of a
statement SQLTy parses; `__rest` matches the remaining words. In `compare` and `assign`,
`contains` lists function calls, found at any depth of the value: the first in the text
counts, and `where.column` MAY list parts of a name, as `*password*`. A message MUST name
what `__x` matched as the source writes it, except a keyword the pattern lists, and names
folded as the database does: a column, a policy and its table, the table of an `ALTER TABLE`
action, an `UPDATE`, a `DELETE` or an `INSERT` of a migration, and of an index SQLTy cannot parse;
`r[diagnostics.rules.patterns.cost]` says where a long one ends.
A column type matches without the schema `pg_catalog`, never in another schema, by the
innermost element of an array, and with any modifier unless the pattern has one. For each
subject the first pattern of a rule that matches reports, once; the patterns of different
rules never hide each other. A `fix` replaces the words the pattern names and keeps the rest
of the column, in the case the source uses.
Verified by: tests/mdtest/check/migrations/pattern_rules.md, tests/mdtest/check/migrations/security.md, tests/mdtest/check/migrations/schema_style.md, tests/mdtest/check/security_queries.md

r[diagnostics.rules.patterns.subjects]
`ALTER TABLE __table ...` MUST match each action of the statement by itself, `IF EXISTS`,
`ONLY` and the name of a constraint left out. `partition` matches each partition with bounds
that a statement creates or attaches, when its table has a default partition. `query UPDATE`
and `query DELETE` match each such statement of a query, one in a CTE too, by its target and
its `WHERE`. `policy` matches each `USING` and `WITH CHECK` of a policy as the last migration
leaves it; `__rest` is then the names and strings its expression reads, and a rule reports a
policy once, for the first clause that fits. `write __column = __value` matches each value that
an `INSERT` or an `UPDATE` of a query puts in a column of the schema, and for the rules about
NULL each value a `MERGE` does; `condition` each `=`, `IN`, `NOT IN`, `LIKE` and `ILIKE` that a
rule about values or indexes looks at. Both name a column by the last name of its table, or by
the name the query gives the table. An option of
`REINDEX` or `REPACK` that is turned off counts as absent. An action is matched in a statement
SQLTy cannot parse too, with the conditions its words decide.
Verified by: tests/mdtest/check/migrations/pattern_facts.md, tests/mdtest/check/missing_where.md, tests/mdtest/check/policies.md, tests/mdtest/check/migrations/backfills.md, tests/mdtest/check/null_writes.md, tests/mdtest/check/literal_write.md, tests/mdtest/check/unmatched_literal.md, tests/mdtest/check/nullable_not_in.md, tests/mdtest/check/index_rules.md

r[diagnostics.rules.patterns.facts]
`when` MUST list conditions of the statement or action, all of which hold, and a condition in
`where` holds for what its wildcard matched. Both come from one closed list, described in
`patterns/README.md`. A pattern MUST NOT read the schema, the transaction or a function in any
other way. The engine MUST look a fact up only for a statement whose words match a pattern that
needs it, at most once per statement or action, and at a cost
`r[diagnostics.rules.patterns.cost]` allows. In a message `{locks}` names the locks of the
statement, `{lock}` those on the tables the pattern names and `{held}` those the transaction
holds on them, as `r[diagnostics.migrations.locks]` words them, and `{remedy}` the fix of
`r[diagnostics.migrations.runner]`. `{listed}` names the values the schema allows a column and
`{values}` the constants compared with it or written to it.
Verified by: tests/mdtest/check/migrations/pattern_facts.md, tests/mdtest/check/migrations/lock_modes.md, tests/mdtest/check/migrations/locking.md, tests/mdtest/check/migrations/default_volatility.md

r[diagnostics.rules.patterns.docs]
The page of a rule written as patterns MUST have the section "What it matches", generated from
its file by `make generate-docs`: each pattern in the order it is tried, the values and
conditions of its wildcards, what the rest of the statement contains or lacks, and its fix. A
page whose section differs from the patterns fails the tests. `sqlty rule NAME` prints the
section without its markers.
Verified by: tests/test_docs.py::test_generated_reference_is_current, tests/test_docs.py::test_a_pattern_is_described_in_words, rust/crates/sqlty-rules/tests/registry_compiler.rs

r[diagnostics.rules.patterns.cost]
The build MUST compile the patterns into one deterministic automaton. Matching MUST read
each statement once for all patterns, nested expressions included, and stop at the first
word after which no pattern can match: its time grows at most linearly with the words of the
statement, their nesting and the findings, and does not grow with the number of patterns. It
MUST NOT build the text of a column type, a call, a comparison or a grant that no pattern
accepts. A message MUST quote at most 200 characters of each part of the source it names,
and end a longer one with `…`.
Verified by: rust/crates/sqlty-sql/tests/scaling.rs, rust/crates/sqlty-sql/src/analyzer/inference.rs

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
Name rules other than `unsupported-syntax`, `duplicate-alias`, `rejected-query` and, for a
built-in type, `unknown-type` MUST be judged only when a schema is configured, and tables,
columns and ambiguity only in the `postgres`, `mysql`, `sqlite`, `mariadb` and
`cockroachdb` dialects.
Verified by: tests/mdtest/check/names/schema_less_and_dialects.md, docs/reference/rules/unknown-type.md, tests/mdtest/mariadb/mariadb.md, tests/mdtest/cockroachdb/cockroachdb.md

r[diagnostics.rules.no-guess]
A suggestion or fix MUST be offered only when it is unambiguous: a tie between candidate
names offers none ([adr/0014](../adr/0014-diagnostics-rules-and-fixes.md)).
Verified by: tests/test_name_rules.py

r[diagnostics.rules.select-star]
`select-star`, and `select-star-no-schema` without a schema, MUST report every star of the
outer `SELECT` (each arm of a set operation) and of every `RETURNING`. In the `SELECT` of a
CTE, or of a derived table in the `FROM` of a `SELECT`, they MUST report a star unless its
columns are fixed by the query: every relation it stands for is a CTE written before it or a
derived table, and no output column of that relation comes from a star, or a `TABLE` command,
that is not itself fixed. `VALUES` columns are fixed; those of a table, view, function,
pivot, pipe operator or expression that spreads into several columns (`(row).*`,
`COLUMNS(*)`) are not, nor are those of a relation the rule cannot resolve in the same `FROM`.
A recursive CTE's reference to itself is fixed when the arms before it are. Column aliases fix
nothing. A star in `EXISTS`, `IN`, a scalar subquery, the source of an `INSERT`, `count(*)` or
`(row).*` MUST NOT be reported. The cost MUST stay linear in the query.
Verified by: tests/mdtest/check/star_expansion.md, tests/mdtest/queries/named_queries.md, rust/crates/sqlty-sql/tests/api.rs

r[diagnostics.rules.untyped-complete]
With the first six Name rules enabled and a schema configured, a result column MUST NOT
be left untyped without a diagnostic that says why, and an expression column the driver or
`types` gives a host type MUST NOT get `unsupported-syntax`. One whose SQL type is known but
has no host type MUST get `unknown-type`.
Verified by: tests/mdtest/postgres/psycopg_ranges.md, tests/mdtest/check/names/tables_and_columns.md, tests/mdtest/check/names/functions_and_types.md, tests/test_core_invariants.py::test_sum_of_an_unknown_schema_column_is_untyped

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

r[diagnostics.migrations.runner]
A statement MUST be judged by how the migration tool runs the section that holds it, as the
table below says.
Under `statements` each statement commits, and only `BEGIN` and `COMMIT` in the file open and
end a transaction. Under `transaction` one is open from the first statement: `COMMIT` or
`ROLLBACK` ends it, and `BEGIN` inside it starts none. What follows runs as `statements` in
goose, which sends statement by statement; dbmate and sqlx send the section or file as one
query inside their transaction, so there it goes on as under `one-query`.
Under `one-query` the statements are one transaction: `COMMIT` or `ROLLBACK` releases its
locks and new enum values, and the statements after it are another one, so PostgreSQL still
refuses `CONCURRENTLY` and `VACUUM` anywhere in the section; a section of one statement runs
on its own. The end of a section ends its transaction, and every rule that follows `BEGIN`
and `COMMIT` judges a tool's transaction the same way. In a tool's transaction,
`concurrently-in-transaction` MUST name the tool and a fix that works under it, and
`multi-table-lock`, `locked-backfill`, `constraint-scan` of a validation and
`enum-value-in-transaction` MUST say to move the statement to the next migration instead of
`COMMIT`.
Verified by: tests/mdtest/check/migrations/transactions.md

| File | A section is run as |
|------|---------------------|
| goose (it has a `-- +goose Up` marker) | `transaction`; with a `-- +goose NO TRANSACTION` line anywhere in the file, `statements` |
| dbmate, each `-- migrate:up` section | `transaction`; with `transaction:false` on that line, `one-query` |
| any other, with `migration-tool = "sqlx"` | `transaction`; a file that starts with `-- no-transaction`, `one-query` |
| any other, with `migration-tool = "golang-migrate"` | `one-query` |
| any other | `statements` |

goose sends together what stands between two lines whose last word before a `--` ends with
`;`, and a whole `StatementBegin` block. Where no transaction is open, statements sent
together run as `one-query`; a transaction that `BEGIN` or goose opened goes on over them
until `COMMIT` or `ROLLBACK`, and what they hold after that is `one-query` again.

r[diagnostics.migrations.concurrently-advice]
`missing-concurrently` on a statement inside a transaction, the file's own or its tool's,
MUST add that `CONCURRENTLY` needs a migration without one, as that tool writes it. Not for
`REFRESH MATERIALIZED VIEW CONCURRENTLY`, which PostgreSQL accepts there.
Verified by: tests/mdtest/check/migrations/transactions.md

r[diagnostics.migrations.sections]
A deploy never runs a down section of a goose or dbmate file, so it MUST be neither judged
nor replayed, in `sqlty breaking` and in the types read from `schema` or `migrations`, in
every host. A marker is a line read as the tool reads it, whatever SQL surrounds it (a
string, a dollar quote, a block comment): for goose, a line that starts with `--`, holds
`+goose` and without both reads `Up` or `Down` in any case; for dbmate, a line that starts
with `--`, then optional spaces and `migrate:up` or `migrate:down`, followed by nothing or
by options. The first up marker names the tool, and only its markers count. A down section
runs from a down marker below an up marker to the next up marker or the end of the file, and
ends the statement above it. Every other line is read, so a file the tool rejects for a down marker without an up marker
above it is read whole. `StatementBegin` and `StatementEnd` do not end a section.
Diagnostics keep the lines and columns of the file. ESLint sends the files apart, so each is
read by its own markers; the playground has one schema text and reads the markers over it.
Verified by: tests/mdtest/check/migrations/sections.md, rust/crates/sqlty-cli/tests/native.rs::a_down_section_is_not_judged, rust/crates/sqlty-project/tests/workspace.rs::a_down_section_is_not_replayed_for_types

r[diagnostics.migrations.fixes]
A Migration rule MUST offer a fix exactly where the safe statement follows from the reported
one and the migrations before it, as the `diagnostics.migrations.fixes.*` requirements say. The
fixes of a file applied together MUST leave no finding its rules did not report before, and a
second `breaking --fix` MUST change nothing. Each fix keeps the case of the statement's keywords
and writes a name as the statement does, or quoted where PostgreSQL needs it. A statement it adds
ends with `;` and stands on a line of its own with the indentation of the reported one: before
it, above the comments directly over it but below a tool's marker, or after its line. No fix adds
a statement between two on one line, nor between a statement and a block comment that starts on its
line. Edits that depend on another fix (`r[diagnostics.migrations.fixes.lock-timeout]`) are made in
a second pass of the same run, and a fix that several baselines call for is made once.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.runner]
The fixes of `missing-concurrently`, `concurrent-index-if-not-exists` and `constraint-scan` MUST
NOT be offered inside a transaction, the file's own or its tool's
(`r[diagnostics.migrations.runner]`). Where the tool sends a section as one query, a statement
alone in it takes no fix that adds one if PostgreSQL would then refuse it (`VACUUM`, `REPACK` of
every table, `CONCURRENTLY`), if it is an index build that could be `CONCURRENTLY`, or if the fix is that of
`constraint-scan`.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.concurrently]
`missing-concurrently` MUST add `CONCURRENTLY` to `CREATE INDEX`, and to a `DROP INDEX` of
one index without `CASCADE` that the migrations name, unless they partition its table.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.if-not-exists]
`concurrent-index-if-not-exists`, and `missing-concurrently` on `CREATE INDEX IF NOT
EXISTS`, MUST remove `IF NOT EXISTS` and add `DROP INDEX CONCURRENTLY IF EXISTS` of the
index, qualified as its table is, before the statement; not when the baseline or an earlier
statement defines an index of that name.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.not-valid]
`constraint-scan` MUST add `NOT VALID` to a named `CHECK` or `FOREIGN KEY` constraint of
`ALTER TABLE ... ADD CONSTRAINT`, and add `ALTER TABLE ... VALIDATE CONSTRAINT` of it after the
statement; not to a foreign key of a partitioned table, which PostgreSQL before 18 refuses.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.doubt]
The fix of an `IF NOT EXISTS` index MUST be offered only when the earlier statements are all of
kinds SQLTy follows and none leaves open which indexes its table has. A `DO`, `search_path` or
schema rename leaves every table open; a partition, `LIKE`, unnamed index, `EXCLUDE`, `USING INDEX`,
`SET SCHEMA` or index name used twice leaves its table open. No fix may add `CONCURRENTLY` or
`NOT VALID` to a table that such a statement may have partitioned. On PostgreSQL, a fixed migration
MUST leave the tables and rows that the original does.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.lock-timeout]
`missing-lock-timeout` MUST offer a fix only when its `max` is set, because the migration tool may
set a timeout SQLTy cannot see. It MUST add `SET lock_timeout = '<max>'` before the first statement
of the file that it reports or would report once the other fixes are applied: a `CONCURRENTLY` they
write needs no timeout, and one that expires while it waits leaves an invalid index. A
`SET lock_timeout` above `max` MUST get `max` as its value instead. The rule reports a file once, so
its fix MUST do the same for each later statement that would then be the first reported.
Verified by: tests/mdtest/check/migrations/fixes.md

r[diagnostics.migrations.fixes.truncate]
`truncate-cascade` MUST NOT offer a fix: a table named by mistake loses its rows.
Verified by: tests/mdtest/check/migrations/fixes.md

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
