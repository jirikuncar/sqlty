# Go

r[hosts.go.surface]
`sqlty.SQL[R, P]` MUST type a query string with its row struct and parameters, and `pgxq`
MUST run it with pgx v5; neither links the engine nor needs cgo.
Verified by: go/pgxq/pgxq_test.go

r[hosts.go.vet]
`sqlty-vet`, under `go vet` and as a golangci-lint plugin, MUST check every `SQL[R, P]`
against the schema of the nearest configuration above each Go file, report each finding
on one line naming its rule, and offer the engine's fixes as suggested fixes.
Verified by: go/analyzer/analyzer_test.go, go/golangci/plugin_test.go

r[hosts.go.drivers]
A string literal, named constant or constant concatenation passed as the query of a
`database/sql`, pgx v5, sqlx or scany call that `sqlty-vet` checks for `SQL[R, P]` MUST,
when a schema is set, be checked with the SQL rules, and its placeholders compared with the
call's arguments (`param-count-mismatch`): sqlx's `Named` functions bind `:name`, pgx named
arguments `@name` (`r[hosts.go.drivers.named]`), `sql.Named` values as their driver does
(`r[hosts.go.drivers.sql-named]`), the others numbered placeholders. Without a schema it
MUST produce nothing. The engine counts, matches names and judges; the analyzer passes it
the constant, the number of arguments and the names they give.
Verified by: go/analyzer/testdata/plain/plain.go, rust/crates/sqlty-wasm/tests/declared.rs

r[hosts.go.placeholders.pgx]
A Go query on PostgreSQL or CockroachDB MUST read `@name` as a named placeholder, as pgx's `NamedArgs`
rewrite reads it (`@`, then an ASCII letter or `_`, then ASCII letters, digits or `_`,
outside strings, quoted identifiers, dollar quotes and comments), when it is the query of a
call given a pgx rewriter (`r[hosts.go.drivers.named]`), or of a `SQL[R, P]` whose `P`
declares parameters while the query has no numbered placeholder. A name used again keeps
its number, so `P` lists the names in order of first use. Elsewhere `@` stays an operator
(`@x`, `@@`, `<@`), and the Python and TypeScript hosts read `@name` as before.
Verified by: rust/crates/sqlty-sql/tests/placeholders.rs::pgx_names, rust/crates/sqlty-wasm/tests/declared.rs::pgx_named_arguments_read_at_placeholders, go/analyzer/testdata/named/named.go

r[hosts.go.drivers.named]
A pgx v5 or `pgxscan` call, or a `r[hosts.go.helpers]` call, whose first argument after the
query and any `QueryExecMode` or `QueryResultFormats` options is a `pgx.NamedArgs`, a
`pgx.StrictNamedArgs`, a call of `pgx.StructArgs` or `pgx.StrictStructArgs`, or another
`pgx.QueryRewriter` (whose names are not known), MUST check
the query's SQL as `r[hosts.go.drivers]` does, and report as `param-count-mismatch` any
numbered placeholder (the rewrite leaves it in place, bound to a named value) and any
argument after the rewriter (pgx drops it). When the names are known, from a composite
literal with constant string keys or the struct type of a `StructArgs` argument (its
exported fields, named by the `db` tag up to its first comma, else the field name;
`db:"-"` and embedded structs skipped, as pgx does), it MUST report as
`param-count-mismatch` each `@name` no name binds (pgx binds NULL, or fails for the
`Strict` forms) and, for the `Strict` forms, each name no placeholder uses. With
`SQL[R, P]`, each value MUST fit the parameter of `P` its placeholder numbers
(`param-type-mismatch`), as values of sqlx's `Named` functions do. A query with `@name`
placeholders given positional or `sql.Named` arguments MUST be `param-count-mismatch`.
`P` is matched by position: its parameter names are not compared with the `@name`s. Names in a map
variable, and the errors `StructArgs` raises for an empty `db` tag or a repeated name, are
not checked. The engine matches names and reports; the analyzer passes it the names and
compares Go types.
Verified by: go/analyzer/testdata/named/named.go, rust/crates/sqlty-wasm/tests/declared.rs::pgx_names_are_judged

r[hosts.go.drivers.sql-named]
A `database/sql` call whose arguments after the query are all `sql.Named` values MUST be
checked as its driver binds them. On SQLite by name: each `:name`, `@name` or `$name`
placeholder no argument names, and any `?` placeholder (mattn/go-sqlite3 leaves it NULL),
is `param-count-mismatch`, and with `SQL[R, P]` each value fits its parameter
(`param-type-mismatch`). On PostgreSQL and CockroachDB by position, as pgx's and lib/pq's `database/sql`
drivers drop the names, so the values are checked as other arguments are (a query read
with pgx's `@name`s is `r[hosts.go.drivers.named]`). On MySQL and MariaDB the
call is `param-count-mismatch`, since go-sql-driver/mysql rejects named arguments. Other
dialects, and a call that also passes a `sql.Out` or a value without a name, are not
checked.
Verified by: go/analyzer/testdata/sqlite/sqlite.go, go/analyzer/testdata/mysql/mysql.go, go/analyzer/testdata/databasesql/databasesql.go, rust/crates/sqlty-wasm/tests/declared.rs::sql_named_arguments_bind_as_the_driver_does

r[hosts.go.drivers.dynamic]
A query that is not a constant string, passed to a call `r[hosts.go.drivers]` names or
converted to `sqlty.SQL`, MUST be reported at the query as `dynamic-query`, under that
rule's severity, except as `r[hosts.go.functions]`, `r[hosts.go.in.result]` and
`r[hosts.go.in.rebind]` say; `string(q)` of a `sqlty.SQL` value is not reported.
Verified by: go/analyzer/testdata/plain/plain.go, go/analyzer/testdata/dynamic/dynamic.go

r[hosts.go.drivers.destinations]
The destination of a sqlx or scany `Get` or `Select` MUST be judged against the columns of
a constant query as it is for a `SQL[R, P]` whose `R` is another type: each column needs a
field (`column-name-mismatch`) of a type and nullability that reads it
(`column-type-mismatch`, `nullable-mismatch`), and a value or a non-slice destination its
number of columns (`column-count-mismatch`). `redundant-optional` MUST NOT be reported,
since one struct may serve several queries. Without a schema, or when the query's columns
are unknown, the destination MUST NOT be judged.
Verified by: go/analyzer/testdata/plain/plain.go, go/analyzer/testdata/prepared/prepared.go, go/analyzer/testdata/noschema/noschema.go, go/analyzer/testdata/graph/graph.go, rust/crates/sqlty-wasm/tests/declared.rs

r[hosts.go.prepared]
A statement prepared from a constant query or a `SQL[R, P]`, called directly or held in a
local variable, MUST be checked as the query is: its calls as the driver calls of the same name given that
query, for arguments (`r[hosts.go.drivers]`, `r[hosts.go.drivers.sql-named]`) and
destinations (`r[hosts.go.drivers.destinations]`). Such a statement comes from
`database/sql`'s `Prepare`, sqlx's `Preparex` or, binding `:name` from its one argument as
`NamedExec` does, sqlx's `PrepareNamed`, in every form (`Context`, method, package
function), and from `Tx.Stmt`, `Tx.Stmtx` or `Tx.NamedStmt` (and their `Context` forms) of
one. A slice given to a
`PrepareNamed` statement MUST be `param-type-mismatch`, since only `NamedExec` and
`NamedQuery` expand one. The query's own findings, `dynamic-query` included, MUST be
reported once, at the prepare call.
Verified by: go/analyzer/testdata/prepared/prepared.go, go/analyzer/testdata/databasesql/databasesql.go

r[hosts.go.prepared.unknown]
A statement held in a field, a map or a package variable, one whose address is taken, or
one assigned from anything but calls `r[hosts.go.prepared]` names, all of one query (or of
`SQL[R, P]` values with identical `P`), MUST NOT be checked.
Verified by: go/analyzer/testdata/prepared/prepared.go, go/analyzer/testdata/databasesql/databasesql.go

r[hosts.go.in]
The query of `sqlx.In(query, args...)` MUST be checked as a driver call's query
(`r[hosts.go.drivers]`), with `?` placeholders in every dialect, each argument binding one
`?`. An argument whose static type is a slice, unless it is exactly `[]byte` or implements
`driver.Valuer`, binds a list: its `?` MUST be an item in parentheses, cast with `::` or not
(an `IN` or `VALUES` list, a function's arguments) or of `ARRAY[...]`, and any other
(`id = ?`, `id = ANY(?)`) is `param-count-mismatch`. Such a list has any number of items, so
what counts them (`insert-value-count`, `insert-missing-column`, `argument-count-mismatch`,
`column-alias-count`, `set-column-count`) MUST NOT be reported, nor, when it may fill a row
of a `VALUES` other than an `INSERT`'s own, `rejected-query` and `unknown-column`. A pointer
to such a slice is `param-type-mismatch`, since sqlx panics on it. An
argument of interface type may be either, so its `?` is not judged, and a call that spreads `args...` is not counted. A `SQL[R, P]` given to `sqlx.In`
is checked for its SQL and row only, not against `P`.
Verified by: go/analyzer/testdata/in/in.go, rust/crates/sqlty-wasm/tests/declared.rs

r[hosts.go.in.result]
The query `sqlx.In` returns, and `Rebind` of it, given to a driver call directly or through
local variables assigned from nothing else, MUST NOT be `dynamic-query`. That call's destination MUST be judged against the columns of the query
given to `sqlx.In` (`r[hosts.go.drivers.destinations]`), and its arguments are not checked
again. `Rebind` is `sqlx.Rebind` or the method of a `DB`, `Tx` or `Conn`.
Verified by: go/analyzer/testdata/in/in.go

r[hosts.go.in.rebind]
`Rebind` of a constant query, a `SQL[R, P]` or a helper's own query parameter
(`r[hosts.go.functions]`), given to a driver call directly or through a local variable
assigned from nothing else, MUST be checked as that value is, with `?` placeholders in every
dialect. `Rebind` of any other value but `r[hosts.go.in.result]`'s is `dynamic-query`.
Verified by: go/analyzer/testdata/in/in.go, go/analyzer/testdata/functions/functions.go

r[hosts.go.mappers]
Destinations of sqlx and scany calls, and the `:name` fields of sqlx's `Named` calls and
`PrepareNamed` statements, MUST be matched to columns by the names the package configures:
the tag key (`db` by default), else the field name as the library's mapper function maps it,
by default `strings.ToLower` in sqlx and `dbscan.SnakeCaseMapper` in scany. A `:name` of a
constant query is matched by name only, since no `P` types it. The mapper
function MUST be one of `strings.ToLower`, `strings.ToUpper` and `dbscan.SnakeCaseMapper`,
or none (names as written), and the tag key a constant. A tag with an empty name leaves its
field without a column in sqlx. The engine MUST map the names, as
Go's `strings` functions do.
Verified by: go/analyzer/testdata/mappers/upper/upper.go, go/analyzer/testdata/mappers/exact/exact.go, go/analyzer/testdata/mappers/global/global.go, rust/crates/sqlty-wasm/tests/declared.rs

r[hosts.go.mappers.sqlx]
A package MUST be read to configure sqlx, for all its sqlx calls, with
`sqlx.NameMapper = f`, `x.MapperFunc(f)`, `x.Mapper = reflectx.NewMapperFunc(tag, f)` or
`x.Mapper = reflectx.NewMapper(tag)`. All but the first set one `DB`'s names, and the package
may use another, so a column MUST be reported only when it has no field by the configured
names nor by sqlx's default ones.
Verified by: go/analyzer/testdata/mappers/upper/upper.go, go/analyzer/testdata/mappers/exact/exact.go, go/analyzer/testdata/mappers/global/global.go, go/analyzer/testdata/mappers/jsontag/jsontag.go

r[hosts.go.mappers.scany]
`Get` and `Select` of a scany `API` MUST be checked as scany's package functions are, by
the names the `API` configures with `dbscan.WithFieldNameMapper(f)` and
`dbscan.WithStructTagKey(tag)`, when a local or package variable assigned once holds what
`pgxscan.NewAPI` or `sqlscan.NewAPI` builds from a `NewDBScanAPI` or `dbscan.NewAPI` result.
Verified by: go/analyzer/testdata/mappers/scany/scany.go

r[hosts.go.mappers.unknown]
Names SQLTy cannot read MUST NOT be judged, except by `r[hosts.go.mappers.tagged]`: those
of a scany `API` built any other way or with any other option, and of every sqlx call in a
package that uses another mapper function or constructor, two different mappers, or sqlx's
`Unsafe`. A mapper set in another package is not seen.
Verified by: go/analyzer/testdata/mappers/constructor/constructor.go, go/analyzer/testdata/mappers/conflict/conflict.go, go/analyzer/testdata/mappers/scany/scany.go, go/analyzer/testdata/sqlxscany/remapped/remapped.go

r[hosts.go.mappers.tagged]
Under a mapper function SQLTy cannot read, a destination or `:name` argument whose every
exported field carries the configured tag key, `-` leaving a field out, MUST still be judged
by the tags, which sqlx's `reflectx` and scany's `dbscan` read before the function. One with an
untagged field stays unjudged, as does every destination under an unknown constructor, a tag
key that is not constant, two tag keys or `Unsafe`. SQLTy reads no tag of its own.
Verified by: go/analyzer/testdata/mappers/unknown/unknown.go, go/analyzer/testdata/mappers/conflict/conflict.go, go/analyzer/testdata/mappers/scany/scany.go

r[hosts.go.functions]
A `[[functions]]` entry whose `import-path` names a Go function or method by its package
path (`example.com/app/db.run`, `example.com/app/db.Store.Run`) MUST make the string
parameter `query-param` names a query: its calls are checked as the calls
`r[hosts.go.drivers]` and `r[hosts.go.drivers.dynamic]` name, through a method value or
method expression too, and the helper's own query parameter it passes on is not
`dynamic-query`. Entries of `[databases.NAME]` and the playground's `sqlty.toml` register
no Go function.
Verified by: go/analyzer/testdata/functions/functions.go, rust/crates/sqlty-ffi/tests/ffi.rs

r[hosts.go.helpers]
A call of a function or method whose last parameters are a `sqlty.SQL[R, P]` and a
variadic `...any` MUST have its variadic arguments checked against `P`, as `pgxq` calls are
(`param-count-mismatch`, `param-type-mismatch`); a call that spreads a slice (`args...`)
is not checked, and one whose first variadic argument is a pgx rewriter is checked as
`r[hosts.go.drivers.named]` says.
Verified by: go/analyzer/testdata/helpers/helpers.go

r[hosts.go.suppression]
`// sqlty: ignore[rule, ...]` in Go MUST suppress the named rules, and `// sqlty: ignore`
every rule, for the findings of `sqlty-vet` on its line only, a finding inside a query
string being on the line the string ends on; a comment that suppresses nothing MUST be
reported as `unused-ignore`. The engine MUST read the comments and judge
what they suppress; the analyzer passes it the comments and findings of each file.
Verified by: go/analyzer/analyzer_test.go, rust/crates/sqlty-python/tests/api/suppress.rs

r[hosts.go.one-line]
A finding's text MUST be one line, because query text is untrusted and CI systems run
workflow commands from output lines ([adr/0001](../../adr/0001-checking-never-runs-user-code.md)).
Verified by: go/analyzer/analyzer_test.go
