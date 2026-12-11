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
call's arguments (`param-count-mismatch`): sqlx's `Named` functions bind `:name`, the others
numbered placeholders; a query given pgx `NamedArgs` is not checked. Without a schema it
MUST produce nothing. The engine counts and judges; the analyzer passes it the constant and
the number of arguments.
Verified by: go/analyzer/testdata/plain/plain.go, rust/crates/sqlty-wasm/tests/declared.rs

r[hosts.go.drivers.dynamic]
A query that is not a constant string, passed to a call `r[hosts.go.drivers]` names or
converted to `sqlty.SQL`, MUST be reported at the query as `dynamic-query`, under that
rule's severity, except where `r[hosts.go.functions]` or `r[hosts.go.in]` says otherwise; `string(q)` of a `sqlty.SQL` value is not reported.
Verified by: go/analyzer/testdata/plain/plain.go, go/analyzer/testdata/dynamic/dynamic.go

r[hosts.go.prepared]
A statement prepared from a query and held in a local variable MUST be checked as the
query is. `database/sql` `Prepare` and `PrepareContext` (on a `DB`, `Tx` or `Conn`) and
sqlx `Preparex`, `PreparexContext` (methods and package functions) give a statement whose
`Exec`, `Query`, `QueryRow`, `Queryx`, `QueryRowx`, `MustExec`, `Get` and `Select` (and
their `Context` forms) are checked as the driver calls of the same name given that query
(`r[hosts.go.drivers]`; `SQL[R, P]` arguments and destinations). sqlx `PrepareNamed` and
`PrepareNamedContext` give a statement whose `arg` is checked as `NamedExec`'s is, except
that a slice is reported (`param-type-mismatch`), and whose `Get` and `Select` destinations
are checked as sqlx's. The prepare call's query is checked once, at the prepare call, also
for `dynamic-query`. `Tx.Stmt`, `Tx.Stmtx`, `Tx.NamedStmt` (and `Context` forms) of such a
statement give the same statement. A statement stored elsewhere (a field, a map, a package
variable), whose address is taken, or assigned from anything but prepare calls of one query
(or of `SQL[R, P]` values with identical `P`) is not checked. The analyzer passes the engine
the statement's query, each argument's type and whether Go assigns it to its parameter of
`P`, and the fields a `:name` can bind; the engine writes the diagnostics.
Status: planned ([plan](../../plans/2026-12-11-go-prepared-in-mappers.md))

r[hosts.go.in]
The query of `sqlx.In(query, args...)` MUST be checked as a driver call's query
(`r[hosts.go.drivers]`), with `?` placeholders in every dialect. Each argument binds one
`?`; an argument whose static type is a slice or a pointer to one binds a list, unless the
type is exactly `[]byte` or implements `driver.Valuer`, and its `?` MUST be an item of a
parenthesized list or of `ARRAY[...]`: a `?` that is a whole operand (`id = ?`) is
`param-count-mismatch`. An argument of interface type, or a call that spreads `args...`, is
not counted. A `SQL[R, P]` given to `sqlx.In` is checked for its SQL and row only, not
against `P`. The query `sqlx.In` returns, held in a local variable assigned only from that
call or from `Rebind` of itself (`sqlx.Rebind` or the method of a `DB`, `Tx` or `Conn`), and
given, directly or through `Rebind`, to a driver call with the arguments `sqlx.In` returns
(`args...`) MUST NOT be `dynamic-query`; that call's destination MUST be checked against
the columns of the query given to `sqlx.In`, and its arguments are not checked again.
`Rebind` of a constant query MUST be checked as that constant, with `?` placeholders;
`Rebind` of any other value stays `dynamic-query`.
Status: planned ([plan](../../plans/2026-12-11-go-prepared-in-mappers.md))

r[hosts.go.mappers]
Destinations of sqlx and scany calls, and the `:name` fields of sqlx's `Named` calls and
`PrepareNamed` statements, MUST be matched to columns by the names the package configures:
the tag key (`db` by default), else the field name as the library maps it, sqlx with
`strings.ToLower`, scany with `dbscan.SnakeCaseMapper` and `.` between nested names. A
package sets sqlx's with `sqlx.NameMapper = f`, `x.MapperFunc(f)`,
`x.Mapper = reflectx.NewMapperFunc(tag, f)` or `x.Mapper = reflectx.NewMapper(tag)` (field
names kept as written), and scany's by building an `API`
(`pgxscan.NewAPI`/`sqlscan.NewAPI` of a `pgxscan.NewDBScanAPI`, `sqlscan.NewDBScanAPI` or
`dbscan.NewAPI` result) with `dbscan.WithFieldNameMapper(f)` or
`dbscan.WithStructTagKey(tag)`, held in a local or package variable assigned once, whose
`Get` and `Select` are then checked as scany's. `f` MUST be one of `strings.ToLower`,
`strings.ToUpper` or `dbscan.SnakeCaseMapper`, and `tag` a constant. With any other
function, option (`reflectx.NewMapperTagFunc`, `dbscan.WithColumnSeparator`,
`dbscan.WithAllowUnknownColumns(true)`) or argument, two different mappers for one library
in a package, or sqlx's `Unsafe`, that library's destinations and fields in the package
MUST NOT be checked. The engine maps field names as Go's `strings` functions do; the
analyzer passes it the field names, tags and the mapper. A mapper set in another package is
not seen.
Status: planned ([plan](../../plans/2026-12-11-go-prepared-in-mappers.md))

r[hosts.go.field-tag]
A `sqlty:"name"` struct tag MUST name the column a field matches for `sqlty-vet` alone; no
runtime library reads it. A `sqlty` name that differs from the name the library is known to
use MUST be reported as `column-name-mismatch` at the tag, naming both: the field's tag of
the library's tag key, or the name a mapper the package sets gives it
(`r[hosts.go.mappers]`). Otherwise the `sqlty` name wins, so a field named by a mapper
`sqlty-vet` cannot read, or one set in another package, is checked by it. With a mapper
in the package that `sqlty-vet` cannot read, a destination whose every exported field carries a `sqlty` tag MUST
be checked by those names, `sqlty:"-"` leaving a field out; one with an untagged field stays
unchecked.
Status: planned ([plan](../../plans/2026-12-11-go-prepared-in-mappers.md))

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
is not checked.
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
