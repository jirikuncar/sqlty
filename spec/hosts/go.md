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
numbered placeholders, a pgx call given named arguments `r[hosts.go.drivers.named]`.
Without a schema it MUST produce nothing. The engine counts and judges; the analyzer passes it the constant and
the number of arguments.
Verified by: go/analyzer/testdata/plain/plain.go, rust/crates/sqlty-wasm/tests/declared.rs

r[hosts.go.placeholders.pgx]
In a Go query on PostgreSQL, `@name` MUST be read as a named placeholder, as pgx's
`NamedArgs` rewrite reads it: `@`, then a letter or `_`, then letters, digits or `_`, outside
strings, quoted identifiers, dollar quotes and comments. A name used again keeps its number,
so `P` of a `SQL[R, P]` lists the names in order of first use. `@` before anything else
stays an operator (`@>`, `@ -1`), and the Python and TypeScript hosts read `@name` as before.
Status: planned ([plan](../../plans/2026-12-11-go-named-params.md))

r[hosts.go.drivers.named]
A pgx v5 or `pgxscan` call, or a `r[hosts.go.helpers]` call, whose first argument after the
query is a `pgx.NamedArgs`, a `pgx.StrictNamedArgs`, or a call of `pgx.StructArgs` or
`pgx.StrictStructArgs`, MUST check the query's SQL as `r[hosts.go.drivers]` does. When the
names are known, from a composite literal with constant string keys or the struct type of
a `StructArgs` argument (its exported fields, named by the `db` tag up to its first comma,
else the field name; `db:"-"` and embedded structs skipped, as pgx does), it MUST report as
`param-count-mismatch` each `@name` no name binds (pgx binds NULL, or fails for the
`Strict` forms), for the `Strict` forms each name no placeholder uses, and numbered
placeholders the rewrite leaves unbound. With `SQL[R, P]`, each value MUST fit the
parameter of `P` its placeholder numbers (`param-type-mismatch`), as values of sqlx's
`Named` functions do. A query with `@name` placeholders given other arguments MUST be
`param-count-mismatch`. The engine matches names and reports; the analyzer passes it the
names and compares Go types.
Status: planned ([plan](../../plans/2026-12-11-go-named-params.md))

r[hosts.go.drivers.sql-named]
A `database/sql` call whose arguments after the query are all `sql.Named` values MUST be
checked as its driver binds them: on SQLite by name, each `:name`, `@name` or `$name`
placeholder no argument names being `param-count-mismatch` and, with `SQL[R, P]`, each
value fitting its parameter (`param-type-mismatch`); on PostgreSQL by position, as pgx's
`database/sql` driver ignores the names, so they are checked as other arguments are; on
MySQL as `param-type-mismatch`, since go-sql-driver/mysql rejects named arguments. A call
that also passes a `sql.Out` or a value without a name is not checked.
Status: planned ([plan](../../plans/2026-12-11-go-named-params.md))

r[hosts.go.drivers.dynamic]
A query that is not a constant string, passed to a call `r[hosts.go.drivers]` names or
converted to `sqlty.SQL`, MUST be reported at the query as `dynamic-query`, under that
rule's severity; `string(q)` of a `sqlty.SQL` value is not reported.
Verified by: go/analyzer/testdata/plain/plain.go, go/analyzer/testdata/dynamic/dynamic.go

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
