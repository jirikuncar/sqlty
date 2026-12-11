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
file sqlty changes keeps its byte order mark and the line ending of its first line.
Verified by: rust/crates/sqlty-cli/tests/cli.rs, tests/test_core_invariants.py::test_crlf_outputs

r[hosts.python.source.version]
Sources MUST be read as the configured Python version (3.12 to 3.15): its standard
library, and closed `TypedDict`s from 3.15 on.
Verified by: tests/mdtest/check/typeddict_qualifiers.md, tests/mdtest/types/typeddict_openness.md
Status: divergent (D10)

r[hosts.python.versions]
Every requirement of this host MUST hold at each `python-version` from 3.12 to 3.15
([adr/0025](../../adr/0025-python-3-12-and-newer.md)), except
where the table below names the version a feature arrives in: from that version on the
requirement holds, below it sqlty MUST do what the table says. A new exception is a row
here and an mdtest at the versions on each side.
Status: planned ([plan](../../plans/2026-12-09-python-versions.md))

| Feature | From | Below it |
|---------|------|----------|
| Syntax: type parameter defaults 3.13, t-strings and `except A, B:` without brackets 3.14, `lazy import` 3.15 | the version named | the module is unparsed (`r[hosts.python.source.unparsed]`), as CPython rejects it |
| A standard-library module or class (typeshed `VERSIONS` and `sys.version_info` guards) | its first version, up to its removal | the name is unresolved |
| `SQLTemplate` and `string.templatelib` at runtime; `SQLTemplate[T]` for t-strings | 3.14 | `sqlty` imports without them; t-strings do not parse (first row) |
| Closed parameter `TypedDict`s (PEP 728), with an explicit `python-version` or `requires-python` | 3.15 | open |

r[hosts.python.versions.suite]
The Python mdtests MUST run at every version from 3.12 to 3.15, read as the environment's
version (not an explicit one). A section that sets `python-version` or `requires-python`
is read at that version, or its lower bound, alone. A section whose result depends on the
version MUST set it and name the row of the table above it tests.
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
query of a driver call MUST be checked against it like a marked query, without a marker, and
seen by `breaking`; `rewrite` MUST leave it as written.
Verified by: tests/mdtest/check/driver_params.md, tests/mdtest/check/sqlite3_params.md, tests/mdtest/check/aiosqlite_params.md, tests/mdtest/check/rustmy_params.md, docs/guide/execute-raw-sql.md

r[hosts.python.marker.psycopg-sql]
`psycopg.sql` compositions (`SQL`, `Identifier`, `Literal`, `format`, `join`) MUST be
evaluated on a model of those classes, never by running them; where the model falls
short, the query is skipped.
Verified by: tests/mdtest/check/psycopg_sql.md, tests/test_rust_compose.py

r[hosts.python.marker.variants]
A query assembled from names bound in branches MUST be checked once per variant, up to
`max-query-variants`, unless `preview = false`. Each arm of a conditional expression among
the arguments of a psycopg `.format()` is a variant too.
Verified by: tests/mdtest/check/query_variants.md, tests/mdtest/check/query_variant_limits.md, tests/mdtest/check/psycopg_sql.md, tests/test_query_variants_spec.py

r[hosts.python.queries-files]
Named queries in `.sql` files (aiosql, sqlc, PugSQL, PgTyped headers, or one query per
file) MUST be checked like queries in source.
Verified by: tests/mdtest/queries/named_queries.md

r[hosts.python.queries-files.protocol]
A `Protocol` given to `typing.cast` around a call that resolves to `aiosql.from_path` with
exactly two arguments, both string literals, the first naming a `queries` file (resolved
against the configuration file's directory) and the second one of `sqlite3`, `aiosqlite`,
`psycopg` or `apsycopg`, MUST be checked against that file. Each named query MUST have a
method of its aiosql name taking `self`, `conn` and, as keyword-only arguments, the
parameters its SQL names; a `*!` method takes one positional argument instead. A missing
method, a method that is neither a query nor the `_cursor` variant aiosql adds for a
select, a parameter name that is not one of the query's, and a return type other than the
one the returns table gives MUST each be one `stale-query-protocol` diagnostic (an error,
fixable). Parameter types MUST be checked as `P` is (`params-type-mismatch`). Rows are the
driver's default tuples: a `tuple[...]` row MUST be checked as a `SQL[tuple[...]]` wrapper
is (`stale-type`, `narrow-type`), and any other row type MUST be `tuple-rows`. A query with
a `record_class` header or `:obj.attr` parameters, and a `_cursor` method, MUST NOT be
checked beyond the method's presence. Any other `cast`, and a `from_path` call with other
arguments, MUST NOT be checked. The playground and ESLint have no query files and MUST NOT
report it, a difference from `r[hosts.parity]`.
Verified by: tests/mdtest/queries/query_protocols.md

r[hosts.python.queries-files.protocol-returns]
A method of a checked protocol MUST be `async def` for `aiosqlite` and `apsycopg`, except a
plain select, and return what the table below gives, with `R` the row type, `T` the type of
a single column and `Iterator` and `AsyncIterator` from `collections.abc`. `conn` is
`sqlite3.Connection`, `aiosqlite.Connection`, `psycopg.Connection[psycopg.rows.TupleRow]`
or `psycopg.AsyncConnection[psycopg.rows.TupleRow]`. The positional argument of a `*!`
method is `collections.abc.Iterable[<Name>Params]`, the generated `TypedDict` of its
parameters.
Verified by: tests/mdtest/queries/query_protocols.md

| Suffix | `sqlite3` | `psycopg` | `aiosqlite` | `apsycopg` |
|--------|-----------|-----------|-------------|------------|
| none | `Iterator[R]` | `Iterator[R]` | `AsyncIterator[R]` | `AsyncIterator[R]` |
| `^` | `R \| None` | `R \| None` | `R \| None` | `R \| None` |
| `$` | `T \| None` | `T \| None` | `T \| None` | `T \| None` |
| `!` | `int` | `int` | `int` | `int` |
| `*!` | `int` | `int` | `None` | `None` |
| `<!` | `int \| None` | `T \| None` (one column), else `R \| None` | `int \| None` | `R \| None` |
| `#` | `str` | `str \| None` | `str` | `str \| None` |

## `SQL[R, P]`

r[hosts.python.sql.generic]
`SQL[R, P]` MUST carry the row type `R` (covariant) and the parameter type `P`
(contravariant, default `Any`); `NoParams` is the `P` of a query without parameters;
`Bound` is a query bound to its arguments; `SQLTemplate[R]` does for t-strings what `SQL`
does for strings; `UNTYPED` marks a row type sqlty cannot infer; `sqlty.JSON` marks JSON of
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
types.
Verified by: tests/mdtest/check/type_annotation.md, tests/mdtest/check/pydantic_lax.md, tests/mdtest/check/literals.md, tests/mdtest/check/json_shapes.md

r[hosts.python.sql.params]
`P` MUST be checked against the query's parameters (`params-type-mismatch`), and the
arguments of a call against `P` or the inferred parameter types (`param-count-mismatch`,
`param-type-mismatch`, `extra-param`).
Verified by: tests/mdtest/check/typed_params.md, tests/mdtest/check/param_counts.md, tests/mdtest/check/param_types.md, tests/mdtest/check/repeated_params.md

r[hosts.python.types.static]
Row and field types MUST be resolved from source: local and imported classes, aliases,
`NewType`, `Annotated`, generics, re-exports and the standard library table, up to a fixed
number of re-export hops; anything else is unknown.
Verified by: tests/mdtest/check/static_resolution.md, tests/mdtest/check/imported_row_types.md, tests/mdtest/types/resolution.md, tests/test_cross_module.py

r[hosts.python.types.drivers]
The Python type of a column MUST be what the dialect's reference driver returns with
default settings (psycopg 3, PyMySQL, `sqlite3`, the DuckDB client), unless `driver` or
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
With `row-style` other than `tuple`, `json-types = "typing.TypedDict"`, or a query-file
protocol to write, generated classes
MUST be written above the first query that uses them, under a `# sqlty: generated`
comment, and kept in step on later runs.
Verified by: tests/mdtest/rewrite/row_style.md, tests/mdtest/rewrite/json_typeddicts.md

r[hosts.python.rewrite.queries-protocol]
`rewrite` and `check --fix` MUST wrap a `from_path` call that
`r[hosts.python.queries-files.protocol]` would check, and that no `cast` wraps, in
`typing.cast(<Stem>Queries, ...)`, `<Stem>` the file name in PascalCase (with `2`, `3`, ...
appended when the module already binds the name to another class), and write that
`Protocol` as a generated class with the `Params` classes its `*!` methods need. Rows are
`tuple[...]` whatever `row-style` says. Calls of one file in one module share one class.
A fix of `stale-query-protocol` MUST make a generated protocol what `rewrite` would write,
and only add missing methods to a hand-written one. `strip` MUST remove a generated
protocol and the `cast` around it, and keep a hand-written protocol, its `cast` and the
generated classes it names.
Verified by: tests/mdtest/queries/query_protocols.md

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
