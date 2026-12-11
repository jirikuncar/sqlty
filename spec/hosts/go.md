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
rule's severity; `string(q)` of a `sqlty.SQL` value is not reported.
Verified by: go/analyzer/testdata/plain/plain.go, go/analyzer/testdata/dynamic/dynamic.go

r[hosts.go.prepared]
A statement prepared from a query and held in a local variable MUST be checked as the
query is: `database/sql` `Prepare` and sqlx `Preparex` (on a `DB`, `Tx` or `Conn`, and
their `Context` forms) give a statement whose `Exec`, `Query`, `QueryRow`, `Queryx`,
`QueryRowx`, `MustExec`, `Get` and `Select` (and `Context` forms) are checked as the driver
calls of the same name taking that query (`r[hosts.go.drivers]`, `SQL[R, P]` arguments and
destinations); sqlx `PrepareNamed` gives a statement whose one argument is checked against
the `:name` placeholders as `NamedExec`'s is, and whose `Get` and `Select` destinations as
sqlx's are. The prepare call's query is checked once, at the prepare call, also for
`dynamic-query`. sqlx's `Tx.Stmtx` and `Tx.NamedStmt` of such a statement give the same
statement. A statement stored elsewhere (a field, a map, a package variable) or assigned
from two prepare calls is not checked.
Status: planned ([plan](../../plans/2026-12-11-go-prepared-in-mappers.md))

r[hosts.go.in]
The query of `sqlx.In(query, args...)` MUST be checked as a driver call's query
(`r[hosts.go.drivers]`), with `?` placeholders in every dialect: each argument binds one
`?`, and a slice argument other than `[]byte` binds a `?` that MUST be an item of an `IN (...)`
list, else `param-count-mismatch`. The query `sqlx.In` returns, held in a local
variable, passed or not through `Rebind` (`sqlx.Rebind` or the method of a `DB`, `Tx` or
`Conn`), and given to a driver call with the arguments `sqlx.In` returns (`args...`) MUST
NOT be `dynamic-query`; that call's destination MUST be checked against the columns of the
query given to `sqlx.In`, and its arguments are not checked again.
Status: planned ([plan](../../plans/2026-12-11-go-prepared-in-mappers.md))

r[hosts.go.mappers]
Destinations of sqlx and scany calls MUST be matched to columns by the names the package
configures: a `db` tag, else the field name mapped by the library's default
(`r[hosts.go.drivers]`) or by a mapper the package sets, `sqlx.NameMapper = f`,
`x.MapperFunc(f)`, `x.Mapper = reflectx.NewMapperFunc(tag, f)` or `reflectx.NewMapper(tag)`
for sqlx, and an `API` built with `dbscan.WithFieldNameMapper(f)` or
`dbscan.WithStructTagKey(tag)` for scany, whose `Get` and `Select` are then checked as
scany's. `f` MUST be one of `strings.ToLower`, `strings.ToUpper` or
`dbscan.SnakeCaseMapper`; with any other function, two different mappers for one library in
a package, or sqlx's `Unsafe` or scany's `WithAllowUnknownColumns`, destinations of that
library in the package MUST NOT be checked. The engine maps field names; the analyzer
passes it the field names, tags and the mapper. A mapper set in another package is not seen.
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
