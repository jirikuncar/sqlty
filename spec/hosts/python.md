# The Python host

Python source is read by `rust/crates/sqlty-python` with ruff's parser, never by importing
it ([core.md](../core.md) `r[core.no-exec]`). User documentation: `docs/guide/`.

## Source

r[hosts.python.source.cpython]
The parser MUST answer only where it reads source exactly as CPython's `ast.parse` does;
anything it cannot prove (byte order mark, NUL, surrogate escapes, grammar-changing
`__future__` imports, CPython tokenizer limits, nesting past `MAX_DEPTH`, files over
`MAX_LEN`, syntax the configured Python version lacks) MUST be treated as unparsed ([adr/0009](../../adr/0009-python-source-matches-cpython.md)).
Verified by: rust/crates/sqlty-python/tests/api/parse.rs::rejects_what_ast_rejects, rust/crates/sqlty-python/tests/api/parse.rs::accepts_what_ast_accepts, rust/crates/sqlty-python/tests/api/parse.rs::syntax_a_version_lacks_is_unparsed, tests/mdtest/check/python_versions.md, tests/test_rust_unparse.py::test_expressions_of_the_package

r[hosts.python.source.unparsed]
A module that does not parse MUST still be checked from what its strings alone tell, by
line, and MUST NOT stop the other modules.
Verified by: tests/mdtest/check/unparsed_query.md

r[hosts.python.source.encoding]
Source MUST be read as UTF-8. A file that is not UTF-8 is reported (exit 2) and skipped; a
file SQLTy changes keeps its byte order mark and the line ending of its first line.
Verified by: rust/crates/sqlty-cli/tests/cli.rs, tests/test_core_invariants.py::test_crlf_outputs

r[hosts.python.source.version]
Sources MUST be read as the configured Python version (3.12 to 3.15): its standard
library, and closed `TypedDict`s from 3.15 on.
Verified by: tests/mdtest/check/typeddict_qualifiers.md, tests/mdtest/types/typeddict_openness.md, tests/mdtest/types/resolution.md

r[hosts.python.versions]
Every requirement of this host MUST hold at each `python-version` from 3.12 to 3.15
([adr/0025](../../adr/0025-python-3-12-and-newer.md)), except
where the table below names the version a feature arrives in: from that version on the
requirement holds, below it SQLTy MUST do what the table says. A new exception is a row
here and an mdtest at the versions on each side.
Verified by: tests/mdtest/check/python_versions.md, tests/mdtest/types/resolution.md, tests/mdtest/types/typeddict_openness.md, .github/workflows/tests.yml

| Feature | From | Below it |
|---------|------|----------|
| Syntax: type parameter defaults 3.13, t-strings and `except A, B:` without brackets 3.14, `lazy import`, unpacking in comprehensions and `case +1:` 3.15 | the version named | the module is unparsed (`r[hosts.python.source.unparsed]`), as CPython rejects it |
| A standard-library module or class (typeshed `VERSIONS` and `sys.version_info` guards) | its first version, up to its removal | the name is unresolved |
| `string.templatelib`, so a `SQLTemplate[T]` of a t-string | 3.14 | `sqlty` and `SQLTemplate` import, but no template exists to wrap; t-strings do not parse (first row) |
| Closed parameter `TypedDict`s (PEP 728), with an explicit `python-version` or `requires-python` | 3.15 | open |

r[hosts.python.versions.suite]
The Python mdtests MUST run at every version from 3.12 to 3.15, read as the environment's
version (not an explicit one). A section that sets `python-version` or `requires-python`
is read at that version, or its lower bound, alone. A section whose result depends on the
version MUST set it and name the row of the table above it tests, in the section or in
its file's introduction.
Verified by: rust/crates/sqlty-python/tests/mdtest.rs::mdtest, tests/mdtest/types/resolution.md

## Finding queries

r[hosts.python.marker]
A plain string literal (single, triple-quoted or implicitly concatenated) whose text
starts with `--sql` or `-- sql`, followed by a line break, MUST be read as a query. `--sql`
followed by a space and SQL is a SQL comment and MUST NOT be read as a query
(`inline-sql-comment`).
Verified by: tests/mdtest/rewrite/basic_rewrite.md, tests/mdtest/rewrite/multiline_queries.md, docs/guide/writing-queries.md

r[hosts.python.marker.no-marker]
A file with no marker, no `SQL[...]` wrapper, no configured helper call and no driver call
MUST produce no diagnostics.
Verified by: tests/mdtest/check/no_markers.md

r[hosts.python.marker.fstrings]
An f-string or raw string with a marker MUST NOT be rewritten (`fstring-skipped`,
`unchecked-query`). A t-string MUST be wrapped as `SQLTemplate[T]` when its fields are
values, and skipped (`tstring-skipped`) when a field changes the SQL text.
Verified by: tests/mdtest/rewrite/templates.md, tests/mdtest/check/templates.md, tests/mdtest/check/template_fields.md

r[hosts.python.marker.helpers]
The string argument of a query helper MUST be read as a query: functions listed in
`[[functions]]`, functions and methods whose parameter is annotated `SQL[...]`, and their
re-exports, resolved statically across modules. A bare-name call to a `[[functions]]`
helper inside the module its `import-path` names MUST be read the same way, at any scope
depth.
Verified by: tests/mdtest/check/annotated_helpers.md, tests/mdtest/check/helper_methods.md, tests/mdtest/check/helper_call_scopes.md, tests/test_helpers.py

r[hosts.python.marker.drivers]
Calls of known drivers (`sqlite3`, psycopg, asyncpg, aiosqlite, rustmy, SQLAlchemy
`text()`, Django `raw`/cursor) MUST be read with their placeholder style and parameter
passing, so their parameters are checked. A receiver annotated with a driver class is one,
also through an alias or `NewType` imported from another checked module. With a schema, the
query of a driver call MUST be read as the query of a helper call is, without a marker: a
literal, a name bound to one, a `psycopg.sql` composition, a concatenation or variants
(`r[hosts.python.marker.psycopg-sql]`, `r[hosts.python.marker.variants]`) is checked against
the schema like a marked query, and a query it cannot read is reported as a helper's is
(`dynamic-query`, `unchecked-query`); the `Any` of `Connection[Any]` is no opt-out. A
driver call that runs the query parameter of the helper it is in, annotated `SQL` or named
by `[[functions]]` `query-param`, is neither reported nor counted: the helper's calls are.
Either way it is seen by `breaking`; `rewrite` MUST leave it as written. A call is a driver
call when its receiver is evident in the file as above, or, for SQLAlchemy `text()` and
Django `raw`, by the call itself; any other call is not.
Verified by: tests/mdtest/check/driver_queries.md, tests/mdtest/check/driver_params.md, tests/mdtest/check/sqlite3_params.md, tests/mdtest/check/aiosqlite_params.md, tests/mdtest/check/rustmy_params.md, docs/guide/execute-raw-sql.md

r[hosts.python.marker.psycopg-sql]
`psycopg.sql` compositions (`SQL`, `Identifier`, `Literal`, `format`, `join`) MUST be
evaluated on a model of those classes, never by running them; where the model falls
short, the query is skipped. A `Literal` is a value of unknown
type and nullability, and `NULL` after `IS`, where only a constant can stand.
Verified by: tests/mdtest/check/psycopg_sql.md, tests/test_rust_compose.py

r[hosts.python.marker.variants]
A query assembled from names bound in branches MUST be checked once per variant, up to
`max-query-variants`, unless `preview = false`. Each arm of a conditional expression among
the arguments of a psycopg `.format()` is a variant too. So is each return of an undecorated
function, defined in the module or imported from another checked module, whose returns are
all literals, names bound to them, conditional expressions of these, or concatenations of
these with its `LiteralString` parameters.
Verified by: tests/mdtest/check/query_variants.md, tests/mdtest/check/imported_fragments.md, tests/mdtest/check/query_variant_limits.md, tests/mdtest/check/psycopg_sql.md, tests/test_query_variants_spec.py

r[hosts.python.marker.variants.limit]
Reading the variants of one query MUST stop once more than 4096 paths or values are held, or
more than `max-query-variants` when that is larger: paths through the branches, values of a
name, an expression or a helper call, and the queries themselves, each counted over all paths.
The arms of a branch or `match` count each on their own until they join. Equal values on paths
that do not differ otherwise count once. It MUST also stop once one expression has been read
for 4 times that many values, equal ones included, by one statement of the function holding the
query and the helpers it calls: the statements and queries before it MUST NOT change the answer.
A query whose reading stops MUST be reported with the limit it passed, `over 4096 variants`,
and not checked on part of its variants, so the number of values read does not multiply with
the parts of a query (`r[perf.linear]`).
Verified by: tests/mdtest/check/query_variant_limits.md, tests/test_composed_edges.py::test_many_variants_are_counted_in_linear_time, tests/test_composed_edges.py::test_an_earlier_call_does_not_change_which_queries_are_checked, tests/test_composed_edges.py::test_an_earlier_statement_does_not_count_for_the_match_holding_the_query

r[hosts.python.queries-files]
Named queries in `.sql` files (aiosql, sqlc, PugSQL, PgTyped headers, or one query per
file) MUST be checked like queries in source. `check --fix` and the editor's quick fix MUST
expand a `select-star` they can expand in Python source, to bare column names without
casts, and edit nothing else in the file.
Verified by: tests/mdtest/queries/named_queries.md, rust/crates/sqlty-cli/tests/cli/fix-sql-star.md

## `SQL[R, P]`

r[hosts.python.sql.generic]
`SQL[R, P]` MUST carry the row type `R` (covariant) and the parameter type `P`
(contravariant, default `Any`); `NoParams` is the `P` of a query without parameters;
`Bound` is a query bound to its arguments; `SQLTemplate[R]` does for t-strings what `SQL`
does for strings; `UNTYPED` marks a row type SQLTy cannot infer; `sqlty.JSON` marks JSON of
unknown shape.
Verified by: tests/test_typecheckers.py, docs/reference/python-api.md

r[hosts.python.sql.row-forms]
`R` MUST be one of: `tuple[...]`, a `NamedTuple`, a `TypedDict`, a dataclass, a Pydantic
model, a `Protocol`, or an alias of one; anything else is `unchecked-row-type`. A union of
tuples, or of named row types, MUST be checked when the query is a plain one-table `SELECT`
whose table `CHECK` splits rows into arms: every arm's row type MUST fit some member. An arm
no tuple member fits is `narrow-type`; an arm no named member fits MUST report the
mismatches of the one member whose `Literal` values match it, else `literal-mismatch`; any
other union is `unchecked-row-type`.
Verified by: tests/mdtest/types/row_types.md, tests/mdtest/types/pydantic_models.md, tests/mdtest/check/aliases_and_generics.md, tests/mdtest/check/match_by_name.md, tests/mdtest/check/union_arms.md

r[hosts.python.sql.row-check]
A row type MUST be checked against the query's columns: count, order or names, types,
nullability, `Literal` values and JSON shapes, by the Row type rules
([diagnostics.md](../diagnostics.md)). Types the driver returns are compared with the
widening a type checker allows (`int` for `float`); Pydantic rows with their lax input
types. A field is checked by its declared type alone: a Pydantic validator, in `Annotated` or as
a method, MUST NOT change what is reported, whether or not it converts the column first.
Verified by: tests/mdtest/check/type_annotation.md, tests/mdtest/check/pydantic_lax.md, tests/mdtest/check/pydantic_validators.md, tests/mdtest/check/literals.md, tests/mdtest/check/json_shapes.md

r[hosts.python.sql.driver-classes]
A column a driver loads as a class of its own (`driver = "psycopg"`: `Range`, `Multirange`;
`"asyncpg"`: `Range`, `BitString` and the geometric classes) MUST be `column-type-mismatch` for a
field or a one-column row type of another known type, as any other column is. The class fits
`object`, `Any` and itself; one its driver definition lists as a tuple (`asyncpg.Point`) fits
`tuple`, and one it lists as a tuple or a sequence (`Multirange`) also the `list`, `tuple`, `set`
or `frozenset` of a Pydantic model that is not strict. A range is neither. A field annotated with a class of the
driver stays undecided: its element type and a missing `| None` are not reported. So does a
column `[types]` ties to a `NewType` of such a class, whose supertype is not read. A class
`[types]` names that no driver loads is unknown, so nothing is reported for it. Go and
TypeScript drivers name no type for these columns, so this holds for Python only.
Verified by: tests/mdtest/postgres/psycopg_ranges.md, tests/mdtest/postgres/asyncpg_types.md

r[hosts.python.sql.helper-none]
A one-column row type of a query helper MUST admit NULL when the helper returns it with `None`:
the type variable of its row parameter (`type[T]`) is a member of a union with `None` in the
return annotation, as in `T | None`, `Optional[T]`, `Awaitable[T | None]` or `list[T | None]`,
wherever it is quoted. A type alias (`r[hosts.python.types.static]`), its own or imported from a
checked module, MUST count as the type it names, its type parameters being those of
`type Maybe[T] = ...` or the `TypeVar`s its module defines, in the order `Maybe = Optional[U]`
names them; the default of a parameter and an alias with a `*Ts` or `**P` parameter are not read.
An annotation of more than 1,000 parts, aliases and each character of a quoted part included, is
read up to there.
A `None` beside a type that holds `T` (`list[T] | None`), an item of a `tuple[...]` row and a
field of a row class keep their check, as does a helper whose definition is not read. Of an
`@overload`ed helper, every overload that takes the row type MUST return it with `None`; the
implementation counts only without overloads. SQLTy cannot tell a helper that returns `None` for
a missing row and raises on a NULL value from one that returns `None` for both, so neither is
reported. Go and TypeScript have no such helpers.
Verified by: tests/mdtest/nullability/optional_helpers.md

r[hosts.python.sql.tied-newtypes]
A `NewType` that a `table.column` entry of `[types]` names is tied to the columns that take
that entry (`r[config.types.foreign-keys]`, `r[config.types.referenced]`): an item of a `SQL[tuple[...]]` or a field of a row
class of that `NewType` MUST be accepted for those columns and for expressions that keep their
type, and reported for any other column whose type is known (`narrow-type`,
`column-type-mismatch`). The `NewType` is the one the name resolves to in the module or the
checked modules, whichever path or alias either side names it by, and a fix or `rewrite` in the
module that defines it MUST write its bare name and import nothing. A tuple item of a `NewType` no entry
names is `narrow-type`; a row class field of one is checked as its supertype, but does not fit a
tied column. A field or an argument of any other type MUST be checked against a tied column as
against the supertype, so tying a column loses no report, except where the supertype is a
class SQLTy does not read (`r[hosts.python.sql.driver-classes]`). A name is resolved only when the text does not already match,
once per module.
Verified by: tests/mdtest/check/tied_newtypes.md

r[hosts.python.sql.params]
`P` MUST be checked against the query's parameters (`params-type-mismatch`), and the
arguments of a call against `P` or the inferred parameter types (`param-count-mismatch`,
`param-type-mismatch`, `extra-param`).
A `str` whose value the source states and that PostgreSQL's input function for the
parameter's type rejects MUST be reported, with the text and the reason the ESLint plugin
gives for the same parameter; text the server takes MUST NOT be. Not read, so not reported:
a parameter with a cast or without an inferred type, JSON for asyncpg, whose connection may
encode it with a codec of its own, the items and end of an array literal, date, time and
interval text that may hold a value, what `json` and `jsonb` reject beyond the syntax of
JSON, and `json` text after a lone surrogate escape.
Verified by: tests/mdtest/check/param_text.md, tests/mdtest/check/typed_params.md, tests/mdtest/check/param_counts.md, tests/mdtest/check/param_types.md, tests/mdtest/check/repeated_params.md

r[hosts.python.sql.sent-types]
In PostgreSQL, an argument for a `%s` or `%(name)s` placeholder whose type psycopg sends with
the value (`UUID`, `date`, `datetime`, `time`, `timedelta`, `Decimal`, `int`, `float`,
`bool`) gives its parameter that type before the query does. A finding that rests on the
type the query alone gives the parameter (`rejected-query` for uses that do not match,
`param-type-mismatch`) MUST NOT be reported when each use of the parameter is one PostgreSQL
is known to accept for the sent type: a cast to text, `IS [NOT] NULL`, or, alone or in
arithmetic SQLTy types, a comparison with a type of the same category (a time and an
interval are not) or an item of the outermost select list. Any other use (another cast, a
function argument, a stored value, a JSON or array operator) MUST keep the finding, and so
MUST another query on the line that has it. A `str`, `None`, a type that may be `None`
and an unknown type are sent as unknown, so the query types them, as it does every parameter
of a driver that sends them untyped. A `--sql` string is judged with the arguments of the
call it is written in. Go and TypeScript drivers send no type of their own, so this holds
for Python only.
Verified by: tests/mdtest/check/sent_param_types.md

r[hosts.python.sql.argument-none]
A placeholder MUST be non-null for a call when the argument it binds excludes `None`: its
type is known and not `None`, or its annotation, that of a parameter or variable bound once,
resolves to a type that excludes `None`. A builtin container with or without arguments, a
`collections.abc` or `typing` container, `Literal`, a class of the standard library table,
an undecorated class of the checked modules whose bases are all such classes, a `NewType`,
and a union or alias of only these exclude `None`; a type without a spelling the parameter checks compare gets no `param-type-mismatch`. `None`,
`Optional`, a union with `None`, `Any`, `object`, a type variable, a protocol and an
annotation SQLTy cannot resolve MUST keep it nullable, as MUST a name that starts as `None`
or that a tuple target binds too ([adr/0011](../../adr/0011-nullability-and-narrowing.md)).
Verified by: tests/mdtest/nullability/check.md

r[hosts.python.sql.field-none]
A field of a marked t-string MUST be read as an argument (`r[hosts.python.sql.argument-none]`)
wherever its row type is: `check` of a `SQLTemplate[tuple[...]]` and of a named row type,
`check --fix` and `rewrite`. The three MUST agree on the type, so `rewrite` reads the names a
module imports from the project's modules too, and only for a module with a marked t-string. Every field MUST stay nullable
in a t-string with a field that is not a value (`:i`, `:l`, `:q`) or that stands in a comment
or a quoted string, and in a module SQLTy does not parse.
Verified by: tests/mdtest/check/templates.md, tests/mdtest/rewrite/templates.md, rust/crates/sqlty-cli/tests/cli/rewrite-fields.md

r[hosts.python.sql.argument-scope]
A name that a `for` target of a comprehension binds has no known type or value in the
comprehension, except in its first iterable, which Python evaluates outside; nor has a
parameter of a `lambda` in its body, its defaults being outside. A decorator, a default, an
annotation or a base class belongs to the scope around its function or class. A class body
sees the names it binds, before that the module's of the same name; its methods, `lambda`s and
comprehensions, first iterables aside, do not see its names. A name declared `global` is the
module's. This holds for the argument a placeholder
binds, for the object a helper or driver method is called on and for the names a query is
read from (`r[hosts.python.marker.helpers]`, `r[hosts.python.marker.drivers]`): a query that
needs a name without a known value is one SQLTy cannot read, and so is a helper's query that
a class body reads from a variable. Elsewhere the
same name MUST keep its type and value, except the text of an argument that a nested function
declares `nonlocal` or any function `global`, which is unknown. For an argument, a binding of a name declared
`nonlocal` or `global` MUST count as one in the function or module that owns the name, and a
name assigned from another name (`limit = value`) MUST keep a type and a declaration without
`None` that both have, so a typed setter leaves a typed variable as it is; the
object a helper method is called on keeps the class each function gives it, as a call on
`None` fails before it runs a query.
Verified by: tests/mdtest/nullability/check.md, tests/mdtest/check/param_types.md, tests/mdtest/check/helper_call_scopes.md, tests/mdtest/check/driver_queries.md, rust/crates/sqlty-python/tests/api/scopes.rs

r[hosts.python.types.static]
Row and field types MUST be resolved from source: local and imported classes, aliases,
`NewType`, `Annotated`, generics, re-exports and the standard library table, up to a fixed
number of re-export hops; anything else is unknown. An alias MUST check as the type it
names, in whatever order queries use it, and be resolved once per module. Inside `list[...]`
and other generics a recursive reference is `Any`. An alias of more than 1,000 members and
arguments is unknown, and so is what a recursive one still refers to after 1,000 steps.
Verified by: tests/mdtest/check/aliases_and_generics.md, rust/crates/sqlty-python/tests/api/types_symbols.rs::an_alias_of_more_than_a_thousand_parts_is_unknown, rust/crates/sqlty-python/tests/api/types_symbols.rs::a_recursive_alias_stops_after_a_thousand_steps, tests/mdtest/check/static_resolution.md, tests/mdtest/check/imported_row_types.md, tests/mdtest/types/resolution.md, tests/test_cross_module.py

r[hosts.python.types.script-folders]
A module in a folder without `__init__.py`, other than the project's directory or its
`src`, MUST be importable by its bare stem only from modules of that same folder, as
CPython puts a script's own folder first on `sys.path`. Two such folders may each hold a
module of the same stem; each importer MUST bind its own folder's module, and an importer
elsewhere neither. A folder without `__init__.py` nested in such a folder MUST be importable
from it by its dotted path (`lib.rows` for `scripts/lib/rows.py` in `scripts/run.py`), as a
namespace package, and a relative import in it starts from that path, unless Python prefers
another module for the path or a prefix of it: a module beside the folder, or, where the
folder is no package, a package or module of that name in the project's directory or its
`src`, or for a first name in the standard library (as typeshed lists it for the project's
Python version). The project and the Python version are the script's, also when a folder
below it has its own configuration. What such a module imports
resolves from the script's folder as well. The cost is linear in the modules times their
depth: each folder's own modules are seen over the shared index, never copied per folder.
Verified by: rust/crates/sqlty-cli/tests/cli/script-folders.md, rust/crates/sqlty-project/tests/workspace.rs::a_script_folder_binds_its_own_module_of_a_shared_stem, rust/crates/sqlty-project/tests/workspace.rs::an_edit_below_a_script_folder_reaches_the_scripts_that_import_it, rust/crates/sqlty-cli/tests/native.rs::a_snapshot_binds_a_script_folder_module_for_its_own_folder, rust/crates/sqlty-python/tests/api/project_modules.rs::a_file_of_a_namespace_folder_is_named_from_the_script_folder, rust/crates/sqlty-project/tests/workspace.rs::a_folder_with_its_own_configuration_is_imported_from_the_script_above_it, rust/crates/sqlty-project/tests/workspace.rs::a_module_that_starts_to_hide_a_script_folder_is_seen_without_being_checked, rust/crates/sqlty-project/tests/workspace.rs::an_edited_parent_relative_import_below_a_script_folder_is_followed, rust/crates/sqlty-project/tests/workspace.rs::a_module_added_at_the_root_hides_the_script_folder_of_its_name, rust/crates/sqlty-project/tests/workspace.rs::the_standard_library_of_the_project_version_hides_a_folder_of_its_name, rust/crates/sqlty-cli/tests/native.rs::a_snapshot_binds_a_namespace_package_nested_in_a_script_folder, rust/crates/sqlty-cli/tests/native.rs::a_snapshot_reads_nested_script_folders_from_the_project_that_holds_them

r[hosts.python.types.drivers]
The Python type of a column MUST be what the dialect's reference driver returns with
default settings (psycopg 3 for PostgreSQL and CockroachDB, PyMySQL for MySQL and MariaDB,
`sqlite3`, the DuckDB client), unless `driver` or
`[types]` says otherwise ([adr/0012](../../adr/0012-python-types-follow-the-drivers.md),
[types reference](../../docs/reference/types.md)).
Verified by: tests/test_driver_values.py, tests/test_duckdb_types.py, tests/mdtest/postgres/python_types.md, tests/mdtest/postgres/asyncpg_types.md

## Rewrite, strip and fix

r[hosts.python.rewrite]
`rewrite` MUST wrap each marked query that returns rows in `SQL[R](...)`, or
`SQL[R, P](...)` when `param-types` is on and the query has parameters, adding the imports
its names need in the configured `import-style`. A query of unknown row type stays
unwrapped, or becomes `SQL[UNTYPED]` with `untyped = "sentinel"`; a statement that returns
no rows stays unwrapped.
Verified by: tests/mdtest/rewrite/basic_rewrite.md, tests/mdtest/rewrite/param_types.md, tests/mdtest/rewrite/untyped.md, tests/mdtest/rewrite/import_style.md, tests/mdtest/rewrite/contract.md, tests/mdtest/rewrite/import_injection.md

r[hosts.python.rewrite.content]
`rewrite` and `strip` MUST edit only the wrapper and import lines, never string content.
`strip(rewrite(x)) == x` MUST hold except for hand-written import lines that `strip`
removes.
Verified by: tests/test_core_invariants.py::test_strip_undoes_rewrite, tests/mdtest/strip/basic_strip.md, tests/mdtest/strip/import_removal.md

r[hosts.python.rewrite.idempotent]
`rewrite`, `strip` and `check --fix` MUST be idempotent: a second run changes nothing.
Verified by: tests/test_core_invariants.py::test_rewrite_and_strip_are_idempotent, tests/test_core_invariants.py::test_fix_leaves_nothing_stale, tests/mdtest/rewrite/idempotency.md

r[hosts.python.rewrite.generated]
With `row-style` other than `tuple` or `json-types = "typing.TypedDict"`, generated classes
MUST be written above the first query that uses them, under a `# sqlty: generated`
comment, and kept in step on later runs.
Verified by: tests/mdtest/rewrite/row_style.md, tests/mdtest/rewrite/json_typeddicts.md

## Magic codec

r[hosts.python.codec]
A file declaring `# coding: sqlty` MUST be decoded as `rewrite` would write it, with
imports joined onto existing lines so line numbers do not change. Files without the
declaration MUST be unaffected, and on any error the source MUST be returned unchanged.
`SQLTY_NO_MAGIC` disables registration.
Verified by: tests/mdtest/codec/basic_codec.md, tests/test_magic_integration.py::test_decode_keeps_source_on_bad_import_style, tests/test_packaging.py::test_magic_pth_startup

## Runtime helpers

r[hosts.python.drivers.helpers]
`sqlty.drivers.psycopg`, `sqlty.drivers.asyncpg` and `sqlty.drivers.rustmy` MUST run a
`SQL[R, P]` query and return rows of type `R`, building named rows with `row_form`. A union
`R` whose members are all tuples, or all `TypedDict`s and `dict`s, MUST be built as those
are; a union of other classes MUST raise `TypeError`.
Verified by: tests/test_psycopg.py, tests/test_asyncpg.py, tests/test_rustmy.py

## Public API

r[hosts.python.api]
`sqlty` exports `SQL`, `SQLTemplate`, `Bound`, `NoParams`, `UNTYPED`, `JSON` and
`row_form`; `sqlty.core`
exports the functions in its `__all__`, each documented in
[python-api.md](../../docs/reference/python-api.md) with a runnable example. A public name
MUST NOT change without a release note.
Verified by: tests/test_docs.py, tests/test_public_api_tests.py
