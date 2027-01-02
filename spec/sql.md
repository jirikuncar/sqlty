# SQL analysis

The SQL engine is `rust/crates/sqlty-sql`. It parses with
[sqlparser-rs](https://github.com/apache/datafusion-sqlparser-rs) and knows nothing of the
host language: it answers SQL types, nullability, value sets and JSON shapes, and maps them
to a host's types only through a type map ([hosts/README.md](hosts/README.md)).

## Dialects

r[sql.dialect.names]
`dialect` MUST accept `postgres` (the default), `mysql`, `sqlite`, `mariadb`, `cockroachdb`
and every other name sqlparser-rs knows (`duckdb`, `clickhouse`, `bigquery`, `snowflake`, `mssql`, ... and
`generic`). An unknown name MUST be a configuration error listing the valid ones.
Verified by: tests/mdtest/type_inference/dialects.md, tests/test_config.py, tests/mdtest/mariadb/mariadb.md, tests/mdtest/cockroachdb/cockroachdb.md

r[sql.dialect.tiers]
Support comes in tiers. PostgreSQL 17, MySQL 8.4 and SQLite 3 are specified by the test
suite: types, nullability, names and rejected SQL. MariaDB 12.3 and CockroachDB 26.4 are
specified as their differences from MySQL and PostgreSQL (`r[sql.dialect.mariadb]`,
`r[sql.dialect.cockroachdb]` and the requirements under them). DuckDB has a specified type mapping and function catalog.
Every other dialect is best effort: it is parsed and typed, its names
are not checked, and `check` prints a note when a schema is configured.
Verified by: tests/mdtest/check/names/schema_less_and_dialects.md, tests/test_duckdb_types.py, docs/guide/name-diagnostics.md, tests/mdtest/mariadb/mariadb.md, tests/mdtest/cockroachdb/cockroachdb.md

r[sql.dialect.generic]
`generic` MUST type functions and operators as PostgreSQL does, and those PostgreSQL lacks
(`IF`, `IIF`) as MySQL or SQLite does.
Verified by: tests/mdtest/type_inference/dialects.md

r[sql.dialect.semantics]
Operator precedence, subscripts, `CASE` resolution, type categories and the column order of
merged `*` MUST follow each dialect's documented behaviour
([adr/0010](../adr/0010-dialect-semantics-in-sql-typing.md)).
Verified by: tests/mdtest/postgres/star_expansion.md, tests/mdtest/sqlite/star_expansion.md, tests/mdtest/postgres/subscripts.md

r[sql.dialect.versions]
With `version` set, syntax and function names the oldest allowed server lacks MUST be
reported as `unsupported-syntax`; without it every version is assumed. An overload a later
release adds to an older name, such as `random(date, date)` in PostgreSQL 19, is not reported.
Verified by: tests/mdtest/check/database_versions.md

r[sql.dialect.postgres-releases]
The PostgreSQL dialect MUST parse and type `ON CONFLICT DO SELECT` and the built-in
functions and types of every release up to PostgreSQL 19, such as `error_on_null`,
`random(date, date)`, `oid8` and `regdatabase`. The function catalog MUST come from the
newest release's documentation and `pg_proc`, and name the release that added each function
after 14.
Verified by: tests/mdtest/postgres/postgresql_19.md, tests/mdtest/check/database_versions.md

r[sql.dialect.postgres-system-functions]
In `postgres`, the statistics functions (`pg_stat_*`) and the input, output and send functions
of the built-in types (`uuid_in`, `uuid_out`, `uuid_send`) MUST be known and typed as
`pg_proc` declares them, NULL where the server can return NULL. An input function whose
result has no SQLTy type, such as `array_in`, `enum_in` or `jsonpath_in`, is known but
untyped (`unsupported-syntax`). An input function takes a `cstring`: an argument typed as
anything else MUST be `rejected-query`. Completion MUST NOT offer the input, output and send
functions. A function that takes or returns `internal`, such as
`uuid_recv`, stays `unknown-function`: no query can call it.
Verified by: tests/mdtest/postgres/system_functions.md, tests/mdtest/completion/completion.md

r[sql.dialect.postgres-aliases]
In `postgres` and `cockroachdb`, a table alias without `AS` MUST be any word PostgreSQL does not
reserve, those other databases reserve included (`settings`, `format`, `pivot`, `asof`). `set`
and `multiset` still need `AS`: the first starts a clause of `UPDATE`, the second an array type.
Verified by: tests/mdtest/postgres/table_aliases.md

r[sql.dialect.postgres-string-continuation]
In `postgres` and `cockroachdb`, plain string literals (`'...'`) with only whitespace and `--`
comments between them, a line break included, MUST be read as one literal, in queries and
schemas. On one line they are a syntax error.
Verified by: tests/mdtest/postgres/string_continuation.md

r[sql.dialect.mariadb]
`mariadb` MUST parse, check names, read placeholders, report `mysql-sql-marker` and type
as `mysql` does, with PyMySQL's Python types, except where the requirements below say
MariaDB 12.3 differs from MySQL 8.4.
Verified by: tests/mdtest/mariadb/mariadb.md

r[sql.dialect.mariadb.returning]
In `mariadb`, `INSERT`, `REPLACE` and `DELETE ... RETURNING` MUST return rows, and
`UPDATE ... RETURNING` MUST be `rejected-query`.
Verified by: tests/mdtest/mariadb/mariadb.md

r[sql.dialect.mariadb.sequences]
In `mariadb`, `CREATE SEQUENCE` MUST be part of the schema and a sequence MUST be named by
`NEXT VALUE FOR s`, `PREVIOUS VALUE FOR s`, `NEXTVAL(s)`, `LASTVAL(s)` and `SETVAL(s, n)`;
a name no `CREATE SEQUENCE` defines is `unknown-table`. They are `BIGINT` (`BIGINT
UNSIGNED` for an unsigned sequence): `NEXT VALUE FOR` and `NEXTVAL` never NULL, `PREVIOUS
VALUE FOR` and `LASTVAL` NULL before the session's first `NEXTVAL`, `SETVAL` NULL when it
does not move the sequence. A result column without an alias keeps the text as written.
Verified by: tests/mdtest/mariadb/mariadb.md

r[sql.dialect.mariadb.schema]
In `mariadb`, a `CREATE TABLE` with `DEFAULT NEXT VALUE FOR s`, `PERSISTENT` columns, vector
indexes, `IGNORED` indexes or `SYSTEM VERSIONING` MUST be read; a `ROW START` or `ROW END`
column is never NULL.
Verified by: tests/mdtest/mariadb/mariadb.md

r[sql.dialect.mariadb.types]
In `mariadb`, `UUID`, `INET4` and `INET6` columns MUST be `str` and `VECTOR(n)` `bytes`, as
PyMySQL returns them; text and bytes in Go and TypeScript too, as go-sql-driver/mysql and
mysql2 return them.
Verified by: tests/mdtest/mariadb/mariadb.md, rust/crates/sqlty-wasm/tests/query.rs::mariadb_types_are_text_and_bytes_in_go_and_typescript

r[sql.dialect.mariadb.functions]
The `mariadb` function catalog MUST come from the help tables of a MariaDB 12.3 server: a
MySQL function MariaDB lacks is `unknown-function`, and every function of the catalog MUST
be typed, by MySQL's rule where MySQL has the function, else by a rule citing MariaDB's
documentation.
Verified by: tests/mdtest/mariadb/mariadb.md, tests/mdtest/type_inference/rule_coverage.md

r[sql.dialect.mariadb.rejected]
In `mariadb`, MySQL syntax MariaDB rejects MUST be `rejected-query`: the `->` and `->>`
JSON operators, `CAST(... AS JSON)`, `LATERAL`, `VALUES ROW(...)` and `JSON_VALUE(...
RETURNING type)`.
Verified by: tests/mdtest/mariadb/mariadb.md

r[sql.dialect.cockroachdb]
`cockroachdb` MUST parse, check names, read placeholders and type as `postgres` does, with
psycopg's Python types and `json-types`, except where the requirements below say
CockroachDB 26.4 differs from PostgreSQL.
Verified by: tests/mdtest/cockroachdb/cockroachdb.md

r[sql.dialect.cockroachdb.upsert]
In `cockroachdb`, `UPSERT INTO t (cols) ...` MUST be read as `INSERT INTO t (cols) ... ON
CONFLICT (primary key) DO UPDATE SET` each listed column to its new value: a column it
leaves out keeps the stored value of a conflicting row, so its default proves nothing.
`RETURNING NOTHING` of any write returns no rows.
Verified by: tests/mdtest/cockroachdb/cockroachdb.md

r[sql.dialect.cockroachdb.historical]
In `cockroachdb`, `AS OF SYSTEM TIME expr` after the `FROM` list of a top-level `SELECT`
MUST be accepted and change no type; in a subquery, a CTE or a branch of a set operation
it MUST be `rejected-query`.
Verified by: tests/mdtest/cockroachdb/cockroachdb.md

r[sql.dialect.cockroachdb.types]
In `cockroachdb`, `INT`, `INTEGER`, `SERIAL` and `SERIAL4` MUST be `BIGINT`, `STRING`
`TEXT`, an integer literal `BIGINT`, and `/` of two integers `DECIMAL`. Other arithmetic of
integers of any width, `^` included, MUST be `BIGINT`, arithmetic of floats of any width
`DOUBLE`, a `DATE` moved by an integer of any width `DATE`, and `b'...'` and `x'...'` bytes, while `B'...'` is a bit string. A table without a
primary key MUST have a hidden, unique `rowid BIGINT NOT NULL` column that `*` leaves out, `rowid_1`
where the table names a column `rowid`.
Verified by: tests/mdtest/cockroachdb/cockroachdb.md

r[sql.dialect.cockroachdb.schema]
In `cockroachdb`, a `CREATE TABLE` as `SHOW CREATE TABLE` prints it MUST be read: index and
column family entries, `STORING`, `USING HASH`, computed columns, `ON UPDATE` expressions and
storage parameters declare no column, and a `NOT VISIBLE` column is left out of `*`.
Verified by: tests/mdtest/cockroachdb/cockroachdb.md

r[sql.dialect.cockroachdb.untyped]
In `cockroachdb`, a parameter sent untyped, as asyncpg sends it, MUST take the type of the
column it is stored in: through `$1 + INTERVAL ...`, a set operation, `SET (a, b) = (SELECT
...)` and `VALUES` after `WITH`, where PostgreSQL makes it an `interval` or `text`.
Compared with a timestamp, `$1 + INTERVAL ...` makes it an `interval`, as in PostgreSQL.
Verified by: tests/mdtest/cockroachdb/cockroachdb.md

r[sql.dialect.cockroachdb.functions]
The `cockroachdb` function catalog MUST come from the built-in functions of a CockroachDB
26.4 server, with their argument and result types: a PostgreSQL function CockroachDB lacks
is `unknown-function`, and a function is typed by the result type of the catalog overload
its arguments match. PostgreSQL's rule types it where that result depends on the arguments
(`anyelement`), and gives its nullability.
Verified by: tests/mdtest/cockroachdb/cockroachdb.md

r[sql.dialect.cockroachdb.rejected]
In `cockroachdb`, PostgreSQL syntax CockroachDB rejects MUST be `rejected-query`: `MERGE`,
`JSON_TABLE` and `TABLESAMPLE`.
Verified by: tests/mdtest/cockroachdb/cockroachdb.md

r[sql.dialect.vendor-version]
`version` MUST be a configuration error with `mariadb` and `cockroachdb`: their catalogs
name no release, and MySQL's and PostgreSQL's version ranges do not apply to them.
Verified by: rust/crates/sqlty-cli/tests/cli/config.md

r[sql.dialect.mysql-returning]
In `mysql`, a `RETURNING` clause of `INSERT`, `REPLACE`, `UPDATE` or `DELETE` MUST be
`rejected-query`, naming `dialect = "mariadb"` for MariaDB: MySQL has none.
Verified by: tests/mdtest/mysql/returning.md

## Schemas

r[sql.schema.text]
A schema is DDL read as text from the configured files, directories and globs, in any
statement order; a statement MAY refer to objects defined later.
Verified by: tests/mdtest/postgres/schema/order_independence.md, tests/test_schema_files.py

r[sql.schema.statements]
`CREATE TABLE`, `ALTER TABLE`, `CREATE VIEW`, `CREATE TYPE` (enum, composite), `CREATE
DOMAIN`, `CREATE FUNCTION`, `CREATE AGGREGATE`, `CREATE EXTENSION`, table inheritance and `search_path` MUST
change the catalog as the database would. A statement that cannot be applied MUST leave
the rest of the schema loaded.
Verified by: tests/mdtest/postgres/schema/alter_table.md, tests/mdtest/postgres/schema/functions.md, tests/mdtest/postgres/schema/inheritance.md, tests/mdtest/postgres/schema/search_path.md, tests/mdtest/postgres/schema/unsupported_syntax.md

r[sql.schema.alter-actions]
In PostgreSQL, each action of an `ALTER TABLE` MUST take effect on its own: one SQLTy cannot read
does not hide the others.
Verified by: tests/mdtest/postgres/schema/alter_table.md

r[sql.schema.lost-keys]
In PostgreSQL, a foreign key MUST go when the key, a column or the table it refers to is dropped,
and stay gone when that is created again. So it MUST prove nothing once the column or the table is
renamed. `DROP CONSTRAINT ... CASCADE` of a name SQLTy does not know counts as dropping every key
of the table, and of one of two keys on the same columns as dropping both.
Verified by: tests/mdtest/postgres/schema/alter_table.md

r[sql.schema.rename-view]
In PostgreSQL, `ALTER VIEW v RENAME TO w`, `ALTER MATERIALIZED VIEW v RENAME TO w` and `ALTER
TABLE v RENAME TO w` MUST move the view `v` to `w` with its columns, comments, rules and triggers;
MySQL's `RENAME TABLE v TO w` and `ALTER TABLE v RENAME TO w` MUST do so too. A view over `v` keeps its
columns.
Verified by: tests/mdtest/postgres/schema/rename_view.md

r[sql.schema.drop-column]
In PostgreSQL, `DROP COLUMN` MUST leave the column to a child table that declared it itself or
still inherits it from another parent, and remove every `CHECK` that names the column, with the
values and the non-null columns it proved, and keep the others, also after a rename. Where SQLTy
does not know a table's constraints (`LIKE`, `INHERITS`), all of them count as naming it.
Verified by: tests/mdtest/postgres/schema/alter_table.md

r[sql.schema.builtin]
The PostgreSQL built-in catalog (`pg_catalog`, `information_schema`) MUST be available
without being configured, with the shared dependencies and role memberships
(`pg_shdepend`, `pg_auth_members`).
Verified by: tests/mdtest/postgres/schema/builtin_catalog.md, tests/mdtest/postgres/schema/introspection.md

r[sql.schema.linear]
Loading MUST stay linear in the number of statements: 4x the statements under 5x the
allocations, with caps on retried bytes and written columns
([adr/0002](../adr/0002-schema-loading-stays-linear.md)).
Verified by: rust/crates/sqlty-sql/src/catalog/mod.rs::statements_on_one_table_do_not_copy_it, tests/test_performance.py::test_many_schema_or_query_files_scale_linearly

r[sql.schema.absent]
Without a schema, a query MUST still be typed from casts and literals; names and `*` are
unknown, and the rules that need a schema are not judged.
Verified by: tests/mdtest/type_inference/contract.md, tests/mdtest/check/names/schema_less_and_dialects.md

## Placeholders

r[sql.placeholders.styles]
`%s`, `%b`, `%t`, `%(name)s`, `%%`, `$1`, `?` and `:name` MUST be read as placeholders in
the PostgreSQL, MySQL, SQLite, MariaDB and CockroachDB dialects, and `@name` and `$name` in SQLite; Go reads
pgx's `@name` in PostgreSQL and CockroachDB where `r[hosts.go.placeholders.pgx]` says. A PostgreSQL query that uses both a JSONB `?`
operator and a `?` placeholder MUST stay uninferred rather than guess which is which. `%` forms are replaced before parsing, as psycopg does.
Verified by: tests/mdtest/type_inference/placeholders.md, tests/mdtest/postgres/params.md, tests/mdtest/corpus/params.md, tests/mdtest/mariadb/mariadb.md, tests/mdtest/cockroachdb/cockroachdb.md

r[sql.placeholders.unknown-type]
A placeholder MUST be read as a value of unknown type, so it never stops inference, and as
NULL for narrowing, so it proves nothing about nullability
([adr/0011](../adr/0011-nullability-and-narrowing.md)).
Verified by: tests/mdtest/type_inference/placeholders.md, tests/mdtest/nullability/narrowing.md

r[sql.placeholders.types]
Each parameter MUST get the type its context gives it (column compared, assigned or
inserted into, function argument, cast), following what the configured driver sends
([adr/0012](../adr/0012-python-types-follow-the-drivers.md)).
Verified by: tests/mdtest/check/param_types.md, tests/mdtest/rewrite/param_types.md

r[sql.placeholders.consistent]
In PostgreSQL, a parameter whose uses deduce types PostgreSQL cannot reconcile MUST be
reported as `rejected-query`, naming the parameter and both types: a comparison with
another type category after the first use, and a function argument or comparison that
deduces another type category for a parameter only stored so far, which PostgreSQL types
last (`INSERT INTO foo (id, value) VALUES ($1, coalesce($1, ''))`). A use of the same
category, a later cast, and a value stored after a `FROM`, `JOIN` or an `UPDATE`'s
`WHERE` typed it MUST stay accepted. A driver may send the type itself
(`r[hosts.python.sql.sent-types]`).
Verified by: tests/mdtest/check/repeated_params.md

## Result types

r[sql.types.rows]
A statement that returns rows (`SELECT`, `VALUES`, `TABLE`, DML with `RETURNING`, also
behind or inside a CTE) MUST have a row type: one entry per result column with name, SQL
type, nullability and, where known, value set and JSON shape. A statement that returns no
rows MUST have none.
Verified by: tests/mdtest/type_inference/contract.md, tests/mdtest/rewrite/contract.md

r[sql.types.rules]
Operators, functions, aggregates and JSON accessors MUST be typed by inference rules in
`rust/crates/sqlty-sql/rules/<dialect>/*.inference.toml`. Every rule MUST cite the vendor
documentation of the targeted version and give its reasoning; overlapping rules for the
same operands are a build error; every rule is asserted by an mdtest.
Verified by: tests/mdtest/type_inference/rule_coverage.md, tests/mdtest/type_inference/inference_rules.md, rust/crates/sqlty-sql/tests/inference_compiler.rs

r[sql.types.rule-signatures]
An inference rule MUST state its syntax and types in one or more signatures,
`Node(types: parameter, ...) -> type`, such as
`AtTimeZone(TIMESTAMP, _: TEXT) -> TIMESTAMPTZ`: the SQL types that choose the rule, the type
a placeholder in that place gets, and the type of the result. Operators, function calls and
SQL's own syntax (`AT TIME ZONE`, `TRIM`, `LIKE`, `BETWEEN`, `CASE`) MUST use this one form.
A result that is not one SQL type (the element of an array, the common type of the branches)
MUST name one of a closed list of computed results. The columns a function returns in `FROM`
MUST be declared in the same form, `-> SETOF ROW(name type, ...)`.
Verified by: rust/crates/sqlty-sql/tests/inference_compiler.rs, tests/mdtest/type_inference/rule_coverage.md, tests/mdtest/postgres/set_returning_functions.md

r[sql.types.rule-agreement]
The type of an expression, its nullability, the types of the placeholders in it and the rule
`--explain` names MUST come from the same rule. Two spellings the server treats as one
function (`timezone(zone, x)` and `x AT TIME ZONE zone`, `btrim(x)` and `trim(x)`) MUST give
the same type, nullability and parameter types.
Verified by: tests/mdtest/type_inference/syntax.md, tests/mdtest/nullability/branches.md, tests/mdtest/type_inference/common_types.md

r[sql.types.rule-automata]
The build MUST compile the signatures of an operator into one deterministic table per dialect,
from the types of the operands that choose the rule, at most two, to that rule. A function or a
form of SQL's syntax finds the few rules of its name by binary search. Choosing a rule MUST NOT
allocate or grow with the number of rules, except those a server version or extension limits.
The build MUST fail when two signatures give one
combination of operand types different results and neither is a special case of the other.
Typing an operand for a parameter MUST keep the cost of a chain or nest of nodes linear.
Verified by: rust/crates/sqlty-sql/tests/inference_compiler.rs, rust/crates/sqlty-sql/src/analyzer/inference.rs::rule_dispatch_does_not_allocate, rust/crates/sqlty-sql/tests/scaling.rs

r[sql.types.rule-versions]
Every inference rule MUST state, for each database it cites in `reference`, the server
versions it holds for (a specifier such as `">=14"`) and the page of that database's
documentation it follows (such as `functions-binarystring.html#FUNCTIONS-BINARYSTRING-OTHER`);
the build fails without them.
Verified by: rust/crates/sqlty-sql/tests/inference_compiler.rs

r[sql.types.rule-version-filter]
With `version` set, a rule whose versions do not admit the oldest allowed version MUST NOT
type an expression: the next rule for the operands does, or the expression stays untyped.
Without `version` every rule applies.
Verified by: tests/mdtest/type_inference/rule_versions.md

r[sql.docs-version]
A link to vendor documentation (`check --explain`, `-- docs:` assertions, function hover
and signature help) MUST name the documentation of the oldest allowed version, raised to
the lowest version the rule or function holds for and lowered to the newest one the vendor
publishes; without `version`, the newest.
Verified by: tests/mdtest/type_inference/rule_versions.md, tests/mdtest/hover/hover.md, rust/crates/sqlty-cli/tests/cli/check.md, rust/crates/sqlty-sql/tests/signatures.rs::signature_help_links_the_oldest_allowed_version

r[sql.types.functions]
A built-in function MUST be typed by its dialect's rules and catalog
(`rust/crates/sqlty-sql/functions/<dialect>.txt`, generated from vendor documentation and
system catalogs); a function defined in the schema by its declared result; any other
function leaves its column unknown.
Verified by: tests/mdtest/type_inference/functions.md, tests/mdtest/mysql/functions.md, tests/mdtest/sqlite/functions.md, tests/mdtest/postgres/schema/functions.md

r[sql.types.postgres-resolution]
PostgreSQL's common-type resolution (`CASE`, `COALESCE`, `GREATEST`, `VALUES`, `ARRAY`,
set operations) and operator selection MUST match what PostgreSQL 17 describes for every
query in `tests/fixtures/pg_common_types.toml`, with no known gaps. `NULLIF` MUST have the type
of the first operand of the `=` it stands for, and `MOD` the common type of its arguments.
Verified by: tests/test_pg_common_types.py, tests/test_pg_operators.py, tests/mdtest/postgres/union_types.md, tests/mdtest/postgres/sql_types.md

r[sql.types.core]
Every expression and result column MUST carry the SQL type the server gives it, or be
untyped; its value set, JSON shape and nullability are kept beside that type. An expression
MUST be typed from the SQL types of its operands, never from a host language's type, and a
host type MUST be derived from the result's SQL type, value set and shape, only when a host
asks. So two SQL types that one host spells alike and another does not (`INT` and `BIGINT`)
MUST stay apart in every operator, function, `CASE` and set operation. A type name outside
SQLTy's type table stays as written, and its host type is unknown.
Verified by: tests/mdtest/postgres/sql_types.md, tests/mdtest/type_inference/type_overrides.md

r[sql.types.integer-literals]
An integer literal MUST have the smallest type that holds it, its sign included in
PostgreSQL: `INT` for 32 bits, `BIGINT` for 64, then `NUMERIC` in PostgreSQL, `HUGEINT` and
`UHUGEINT` in DuckDB. In DuckDB the sign is not part of the literal, so `-2147483648` is
`BIGINT`. In SQLite an integer literal is an integer up to 64 bits and `REAL` past them.
CockroachDB keeps `r[sql.dialect.cockroachdb.types]`.
Verified by: tests/mdtest/postgres/sql_types.md, tests/mdtest/type_inference/dialects.md

r[sql.types.untyped-null]
In PostgreSQL a bare `NULL` or string literal MUST take the type of what it meets, and
`CASE`, `COALESCE`, `NULLIF`, `GREATEST`, `LEAST`, `MAX`, `MIN` or a subquery over nothing but
these MUST be `TEXT`. A set operation MUST be resolved pair by pair in the query's
nesting, so `NULL UNION NULL UNION 1` is reported and `NULL UNION (NULL UNION 1)` is `INT`.
Verified by: tests/mdtest/postgres/sql_types.md, rust/fuzz/tests/properties/analyzer.rs

r[sql.types.server-agreement]
Every comparison of SQLTy with a live PostgreSQL MUST compare SQL types: a column SQLTy types
without a SQL type fails it, as does one whose Python type alone agrees. The generated queries
MUST include integer literals past 32 and 64 bits, untyped `NULL`s and set operations of
three branches.
Verified by: tests/test_pg_describe.py, rust/fuzz/tests/properties/analyzer.rs

r[sql.types.rejected-clauses]
In PostgreSQL these MUST be reported as `rejected-query`: a constant other than an `integer`
position in `ORDER BY`, `GROUP BY` or `DISTINCT ON` of a query; a column in `LIMIT` or `OFFSET`
that does not belong to an enclosing query; a set-returning function in `WHERE`,
`JOIN ... ON`, `HAVING`, `FILTER` or the arguments of an aggregate without `OVER`; `array_append`, `array_prepend`,
`array_remove`, `array_replace`, `array_position`, `array_positions` and `array_cat` on elements
of another type category, whatever the dimensions; and `JSON_OBJECT`, `JSON_ARRAY` or their aggregates `RETURNING` a
number, boolean, date, time, interval, UUID or array. In PostgreSQL and SQLite so MUST `VALUES`
rows of different lengths, once with `insert-value-count`, and an aggregate or window function
directly in the `WHERE` of an `UPDATE` or `DELETE`. A boolean constant, which releases judge
differently, an unqualified `LIMIT` column of a subquery, `VALUES` rows with a star, and joins in
parentheses or in an `UPDATE` are not judged.
Verified by: tests/mdtest/check/rejected_clauses.md

r[sql.types.star]
`*` and `t.*` MUST expand to the columns of the relations they name, in the dialect's
order, merging `USING` and `NATURAL` columns.
Verified by: tests/mdtest/check/star_expansion.md, tests/mdtest/postgres/star_expansion.md

r[sql.types.views-ctes]
Views, CTEs (recursive included), derived tables, `LATERAL` and set-returning functions
MUST be typed like the queries that define them.
Verified by: tests/mdtest/postgres/views.md, tests/mdtest/postgres/cte.md, tests/mdtest/postgres/derived_tables.md, tests/mdtest/postgres/set_returning_functions.md

## Nullability

r[sql.nullability.sound]
A column that the schema or the query shows can be NULL MUST be typed nullable unless SQLTy
proves it is not: `NOT NULL` columns, literals, outer-join sides, aggregates over empty input,
and narrowing by `WHERE`, `ON`, `CASE` and `COALESCE` follow the database's semantics.
Verified by: tests/mdtest/nullability/inference.md, tests/mdtest/nullability/soundness.md, tests/mdtest/nullability/narrowing.md

r[sql.nullability.unknown]
A column whose nullability neither the schema nor the query decides (an unknown function, a
cast of a column without a schema) MUST be of unknown nullability: it is typed `T`, and no
rule reports it as nullable or as not.
Verified by: tests/mdtest/nullability/inference.md, tests/mdtest/nullability/check.md

r[sql.nullability.view-loss]
When a schema change takes a `NOT NULL`, `CHECK` or foreign key from a table, a column of a view
over it, direct, through other views or through a function in `FROM` that returns its rows, that
was not nullable only thanks to it MUST become
nullable. The non-null columns of a view whose query no longer matches the schema (a renamed
column, a moved table, a change SQLTy could not read) get unknown nullability
(`r[sql.nullability.unknown]`). The cost is linear in the size of the schema.
Verified by: tests/mdtest/postgres/views.md, rust/crates/sqlty-sql/tests/catalog.rs

r[sql.nullability.children]
In PostgreSQL, a read of a table without `ONLY` also returns the rows of the tables that inherit
from it, at any depth. A column that one of them lets be NULL MUST be read as nullable. Where a
table `INHERITS` from another, a foreign key or a `CHECK ... NO INHERIT` of the parent MUST NOT
prove anything about the rows read, since the child does not inherit it. `INHERIT`,
`NO INHERIT` and `DETACH PARTITION` MUST add and remove the children. `FROM ONLY`,
`INSERT ... RETURNING` and the check of written values follow the table's own `NOT NULL`. The
cost is linear in the size of the schema.
Verified by: tests/mdtest/postgres/schema/inheritance.md

r[sql.nullability.unenforced]
A PostgreSQL `CHECK` or foreign key that is `NOT ENFORCED`, declared so or turned off with
`ALTER CONSTRAINT ... NOT ENFORCED`, MUST NOT prove a column set, give it a value set, nor
prove a referenced row.
Verified by: tests/mdtest/nullability/check_constraints.md, tests/mdtest/corpus/outer_joins.md

r[sql.nullability.identity]
Nullability facts MUST be keyed by the resolved identity of a column, never its text, and
facts about expressions MUST be dropped when entering a nested `SELECT`.
Verified by: tests/mdtest/nullability/narrowing.md

r[sql.nullability.one-row]
A scalar subquery MUST take the nullability of its column when its query always returns a row:
an aggregate without `HAVING` and without `GROUP BY` other than `()`, a `SELECT` without `FROM`
or `WHERE`, or a `SELECT` without `WHERE`, `GROUP BY` or `HAVING` from a single CTE or derived
table that always returns one by the same test. A `LIMIT`, `OFFSET` or `FETCH`, a set-returning
function in the select list, `DISTINCT ON`, `WINDOW` or `ORDER BY`, an aggregate over the outer
query's columns, a recursive CTE and any other query MUST count as able to return no row.
Verified by: tests/mdtest/nullability/one_row_subqueries.md

r[sql.nullability.unnest]
In PostgreSQL, `unnest` of an array constructor in `FROM` MUST give a column that is NULL only
when one of the elements, in every dimension, can be. Several arrays MUST all be constructors
of equal length for that, since PostgreSQL pads the shorter ones with NULL; elements that are
arrays built elsewhere and every other array MUST stay nullable. So MUST `unnest` in a select
list, which PostgreSQL pads next to any other set-returning function of the query.
Verified by: tests/mdtest/postgres/set_returning_functions.md

r[sql.nullability.origin]
Every value MUST have an origin beside its SQL type, inferred in the one analysis of the query:
`never` NULL, NULL only through a `parameter`, NULL through the `query` whatever the arguments
are, or not decided (`r[sql.nullability.unknown]`), and who it is read from: a table, a parameter
or nobody (a literal). The rules are those of the table below, where `query` > `parameter` >
`never`. A `parameter` origin MUST NOT hide a NULL that the query brings. The type of a returned
column does not depend on its origin.
Verified by: tests/test_pg_nullability.py, tests/mdtest/check/null_writes.md

| Expression | Origin |
|------------|--------|
| column | `never` when `NOT NULL` or narrowed, else `query` |
| parameter, column of a table function over one | `parameter`; `query` for an array constructor padded to a longer one |
| `NULL` / any other literal | `query` / `never` |
| operator or function that is NULL only over a NULL; `CASE`, `UNION` | the highest of its parts |
| `INTERSECT` / `EXCEPT` | the lowest of its sides / that of its left side |
| operator or function that can give NULL over a value (`->>`, `nullif`) | the highest of its parts and of `parameter` where that value is read from parameters alone, else `query` |
| `COALESCE` | the lowest of its parts |
| aggregate other than `count` over a query without `GROUP BY` | `query`; `parameter` where the rows come from parameters alone and no `WHERE`, `FILTER`, join or `LIMIT` drops one |
| scalar subquery | its column's where the subquery always returns a row (`r[sql.nullability.one-row]`), else `query` |

r[sql.nullability.relations]
A `FROM` item, CTE or subquery MUST be typed as its columns with their origins, and by whether it
always has a row. An outer join MUST raise every column of the side it can leave empty to
`query`, for all that reads it later: a `LATERAL` subquery or function after `p LEFT JOIN q` sees
`q` as nullable, unless the `ON` of an inner join before it rules the empty row out. The column that `USING` or `NATURAL` merges MUST have the common type of its two
sides (`r[sql.types.postgres-resolution]`) and be `never` in an inner join, take the origin of
the kept side in a `LEFT` or `RIGHT` join and the highest of both in a `FULL` one, each read
before the join; so MUST `coalesce(a.x, b.x)` over `a FULL JOIN b ON a.x = b.x`. A condition MUST
narrow alike in `WHERE`, `ON`, `USING` and the joined source of a `MERGE`, and in a subquery that
reads the column. A row comparison (`(a, b) = (%s, %s)`, `= ROW(..)`, `IN`) MUST narrow each column
where both sides are row constructors or subqueries, except in DuckDB, where rows compare as
values. A column or expression that `ROLLUP`, `CUBE` or `GROUPING SETS` groups MUST be `query`
whatever `WHERE` proves, unless `HAVING` proves that same key outside an aggregate; an ordinal or an
output name groups what it stands for. A merged column is the column of the side it is read from: in
an inner join the left one, unless only the right one has the common type. Where that side needs a
cast, and in a `FULL` join, it is a key of its own instead, but a subquery reads it from the columns
it merges. A name
that a subquery defines again MUST NOT change what the outer query's columns mean.
Verified by: tests/test_pg_nullability.py, tests/mdtest/corpus/lateral_and_arrays.md, tests/mdtest/check/null_writes.md

r[sql.nullability.server-agreement]
Every rule of `r[sql.nullability.origin]` and `r[sql.nullability.relations]` MUST have a case in
`tests/fixtures/pg_nullability.toml` that a live PostgreSQL judges from both sides: a column
expected `query` MUST return a NULL with arguments that hold none, a `parameter` one MUST return
none with these and one with others, a `never` one MUST return none at all, on empty and filled
tables; its SQL type MUST be the server's (`r[sql.types.server-agreement]`). The generated
queries MUST include `USING`, `NATURAL`, `LATERAL`, CTEs, scalar subqueries and parameters. A new
or changed rule MUST change its case in the same commit.
Verified by: tests/test_pg_nullability.py, rust/fuzz/tests/properties/analyzer.rs::server_agrees

r[sql.nullability.json-null]
A JSON extraction that may yield a JSON null MUST be nullable even under `IS NOT NULL`.
Verified by: tests/mdtest/postgres/json_typing.md

## Value sets and JSON shapes

r[sql.values.literals]
Enum labels, `CHECK (c IN (...))` lists and `CASE` results MUST give a column a value
set, except where the database does not enforce it (MySQL `CHECK` before 8.0.16, columns
with a collation, a PostgreSQL `CHECK` that is `NOT ENFORCED`).
Verified by: tests/mdtest/type_inference/literal_values.md, tests/mdtest/postgres/check_literals.md, tests/mdtest/type_inference/sqlite_check_literals.md

r[sql.values.origin]
A value set MUST keep which columns' `CHECK` constraints it relies on, through views, set
operations and expressions; a constant or an enum label relies on none. When a `DROP CONSTRAINT`
takes values from a column, a view column whose set relies on that column MUST get the type it has
without constraints (an enum's labels, or the plain type), and every other view column MUST keep
its set. A set narrowed with the help of a table's `CHECK` relies on every constraint. A
`DROP CONSTRAINT` on a table whose constraints SQLTy cannot name takes the values of all its
columns, and one on a table SQLTy could not read takes those of every column of every table. The cost is linear in the columns of the views, once per `DROP CONSTRAINT`.
Verified by: tests/mdtest/postgres/check_literals.md, rust/crates/sqlty-sql/tests/analyzer/literals.rs

r[sql.values.input]
In PostgreSQL, a string literal cast to a type (`'x'::type`, `CAST('x' AS type)`, `type 'x'`),
compared with a value of it or written to a column of it, MUST be reported as `rejected-query`
when the type's input function rejects the text: numbers, booleans, `uuid`, `json`, `jsonb`,
`bytea`, `bit`, dates, times, intervals, the built-in ranges and arrays of these. Text the server
accepts MUST NOT be reported, so text whose validity needs more than its syntax is left alone, and
so is text holding a placeholder or an escaped colon the client replaces before it sends it. The
operand of an arithmetic operator is not judged for a type whose operator may take another one.
Verified by: tests/mdtest/check/input_literals.md

r[sql.values.json-shape]
`json_build_object`, `json_agg`, the `jsonb_*` builders and their MySQL counterparts
MUST give a column a JSON shape; JSON of unknown shape stays unknown. A value that is one of
several integer literals MUST have them as its shape; a single literal is an integer.
Verified by: tests/mdtest/postgres/json_shapes.md, tests/mdtest/mysql/json_shapes.md, tests/mdtest/check/json_shapes.md

## Writes

r[sql.writes.read-only]
An `INSERT`, `UPDATE`, `DELETE` or `MERGE` into a view the database cannot write MUST be
reported as `rejected-query`, naming the view and, for a column, the column. PostgreSQL
rejects writes to a materialized view, to a view that is not automatically updatable
(a `FROM` other than one table or view, `DISTINCT`, `GROUP BY`, `HAVING`, `LIMIT`, a set
operation, an aggregate or window call, a top-level `WITH`) and to a view column that is an
expression, unless an `INSTEAD OF` trigger or an unconditional `DO INSTEAD` rule handles the
statement (only a trigger for `MERGE`, judged as PostgreSQL 17 does); SQLite rejects a write
to any view without an `INSTEAD OF` trigger for it. A PostgreSQL view of a view that is not
materialized, and a write SQLTy cannot attribute to one view, MUST NOT be reported.
Verified by: tests/mdtest/postgres/view_writes.md, tests/mdtest/sqlite/view_writes.md

r[sql.writes.conflict-target]
In PostgreSQL and SQLite, an `ON CONFLICT` target whose columns are not exactly those of a
primary key, a unique constraint or a unique index of the table MUST be reported as
`rejected-query`, naming the table. Where only a partial unique index covers them and the
target has no `WHERE`, the message says so; a target with a `WHERE` MUST NOT be reported when
such an index exists. A target column the table lacks is `unknown-column`. A PostgreSQL
`ON CONFLICT DO UPDATE` with no target MUST be reported with or without a schema. A table whose
keys SQLTy cannot list (a partition, a child, a `LIKE` copy, one with a unique index that does
not parse, an unnamed key a `DROP CONSTRAINT` may have dropped, or a `DO` block that names it and
adds a key), a view and `ON CONSTRAINT` MUST NOT be reported. Other databases are not judged.
Verified by: tests/mdtest/check/conflict_targets.md

r[sql.writes.always-true]
An `UPDATE` or `DELETE` whose `WHERE` holds for every row by its literals alone (an
equality of two equal literals that are not null, such as `1 = 1` or `'a' = 'a'`, or an
`OR` with `true` or such a branch) MUST be reported as `missing-where`, like one with no
`WHERE`. A bare `WHERE true` means every row and MUST NOT be reported, nor a
condition whose truth depends on a column or a parameter. The judgment is the one
`constant-check` makes of a `CHECK`, except that a `WHERE` drops a row when it is null.
Verified by: tests/mdtest/check/missing_where.md

## Limits

r[sql.row-locks]
In PostgreSQL, `FOR UPDATE`, `FOR SHARE` and their `KEY` forms MUST be reported as
`rejected-query` on `VALUES`, on a set operation or an operand of one, with `DISTINCT`,
`GROUP BY`, `HAVING`, an aggregate, a window function or a set-returning function in the select
list or `ORDER BY`, in the query or a derived table it locks; and when `OF` names a function, a
qualified table or something the query's own `FROM` does not name, compared without case. In the
statement's outermost query, or a derived table that is its only source with no `WHERE` around it,
a locked table on the nullable side of an outer join MUST be reported unless `WHERE` or a later
join reads it, as PostgreSQL may then read the join as an inner one. CTEs, views, joins in
parentheses and derived tables on a nullable side are not judged.
Verified by: tests/mdtest/check/row_locks.md

r[sql.limits]
Analysis MUST stop at the database limits and leave the result unknown: 4096 columns per
relation, 65535 parameters, `MAX_DEPTH` (1000) nested expressions or set operations, 64
tables merged by a join, 8 MiB of SQL parsed at once ([adr/0003](../adr/0003-bounded-analysis-of-hostile-input.md)).
Verified by: tests/test_threads.py::test_expressions_nested_too_deep_are_not_analyzed, tests/test_threads.py::test_long_chains_of_set_operations_are_not_analyzed, rust/crates/sqlty-sql/tests/api.rs::sql_longer_than_the_limit_is_not_parsed

r[sql.analyze-once]
A query MUST be parsed once and analyzed once per check, its analysis shared by every
rule, its subqueries memoized ([adr/0005](../adr/0005-analyze-each-query-once.md)).
Verified by: rust/crates/sqlty-sql/tests/scaling.rs::work_grows_linearly_with_the_parts_of_a_query

r[sql.statements]
When a string of several statements does not parse as a whole, each statement between its
semicolons outside parentheses MUST be read on its own, so one that does not parse hides none
of the others. The string is then analyzed as if it had parsed: its first statement gives the
columns, the parameters and the diagnostics.
Verified by: tests/mdtest/check/unparsed_query.md, rust/crates/sqlty-sql/tests/scaling.rs::work_grows_linearly_with_the_parts_of_a_query

r[sql.statements.unchecked]
A statement that does not parse MUST NOT be `unparsed-query` when no rule of `check` would read
it: one that starts with `ALTER`, `ANALYZE`, `CHECKPOINT`, `CLUSTER`, `COMMENT`, `CREATE`,
`DROP`, `GRANT`, `IMPORT`, `LOCK`, `REASSIGN`, `REFRESH`, `REINDEX`, `REPACK`, `REVOKE`,
`SECURITY`, `TRUNCATE` or `VACUUM` and defines no query (`CREATE VIEW ... AS SELECT`,
`CREATE TABLE ... AS TABLE`, in MySQL and MariaDB also `CREATE TABLE ... SELECT` and
`ANALYZE`). It returns no rows. The message for another statement points at
that statement, not at one it follows.
Verified by: tests/mdtest/check/unparsed_query.md, rust/crates/sqlty-wasm/tests/query.rs::statements_are_read_on_their_own

## Editor answers

r[sql.editor]
For a cursor in a query the engine MUST answer completion (tables, columns, functions,
keywords, values), hover (types, comments), signature help (from the function catalog),
go to definition (into the schema) and semantic tokens, from the schema and the parsed
query alone.
Verified by: tests/mdtest/completion/completion.md, tests/mdtest/hover/hover.md, tests/mdtest/signature/signature.md, tests/mdtest/definition/definition.md, tests/mdtest/highlighting/highlighting.md

r[sql.editor.budget]
Completion per keystroke MUST NOT grow with the number of tables
([.claude/rules/completion-budget.md](../.claude/rules/completion-budget.md)).
Verified by: benchmarks/test_benchmarks.py

## Formatting

r[sql.format]
`sqlty format` MUST lay out query strings with sqruff, change only the string's content
between its quotes, keep the `--sql` marker and placeholders, and skip queries over the
sqruff size cap.
Verified by: tests/mdtest/format/format.md
