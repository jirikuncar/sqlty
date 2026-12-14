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

r[hosts.go.install]
`sqlty-vet` and the golangci-lint plugin MUST be pure Go and build with `CGO_ENABLED=0`
from a module version, with no checkout: `go install
github.com/jirikuncar/sqlty/go/cmd/sqlty-vet@vX.Y.Z`, and a `.custom-gcl.yml` plugin entry
with `version: vX.Y.Z` and no `path`. Each release MUST ship `sqlty-vet` for every platform
the `sqlty` executable ships for: Linux (static, glibc and Alpine alike) and Windows on x64
and arm64, and macOS on x64 and arm64.
Verified by: go/cmd/sqlty-vet/main_test.go::TestBuildsWithoutCgoForEveryPlatform, tests/test_packaging.py::test_vet_archives_hold_sqlty_vet_and_are_reproducible

r[hosts.go.service]
`sqlty-vet` MUST reach the engine by starting `sqlty service VERSION`, VERSION being its own
version (as `scripts/bump_version.py` writes it, no leading `v`), with the `sqlty` that
`PATH` names, at most once per process, and ask it every question of the run over that one
process, each request naming the directory of the nearest `go.mod` above its file as its
root. It MUST NOT run a `sqlty` found through a relative `PATH` entry.
Verified by: go/engine/engine_test.go::TestNoSqltyOnPathOrOnlyInARelativeEntryIsNone, go/engine/engine_test.go::TestQueryTypesColumnsAndParams

r[hosts.go.service.version]
When `sqlty` is missing, or `sqlty service` exits before answering, `sqlty-vet` MUST fail
each package it checks with one error and no findings, naming its own version, the version
`sqlty version` prints (or that none is on `PATH`) and how to install the matching one, for
example: `sqlty-vet 0.12.0 needs the sqlty executable 0.12.0 on PATH, found 0.11.0 (npm i -g
@sqlty/cli@0.12.0, brew install jirikuncar/sqlty/sqlty, uv tool install sqlty==0.12.0)`. Go
MUST NOT parse SQL or judge a finding itself in that case.
Verified by: go/engine/engine_test.go::TestASqltyOfAnotherVersionIsRefusedWithHowToInstallThisOne, go/cmd/sqlty-vet/main_test.go::TestWithoutSqltyEveryPackageFailsWithHowToInstallIt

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
A Go query on PostgreSQL MUST read `@name` as a named placeholder, as pgx's `NamedArgs`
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
(`param-type-mismatch`). On PostgreSQL by position, as pgx's and lib/pq's `database/sql`
drivers drop the names, so the values are checked as other arguments are (a query read
with pgx's `@name`s is `r[hosts.go.drivers.named]`). On MySQL the
call is `param-count-mismatch`, since go-sql-driver/mysql rejects named arguments. Other
dialects, and a call that also passes a `sql.Out` or a value without a name, are not
checked.
Verified by: go/analyzer/testdata/sqlite/sqlite.go, go/analyzer/testdata/mysql/mysql.go, go/analyzer/testdata/databasesql/databasesql.go, rust/crates/sqlty-wasm/tests/declared.rs::sql_named_arguments_bind_as_the_driver_does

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
Verified by: go/analyzer/testdata/functions/functions.go, rust/crates/sqlty-cli/tests/service.rs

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
