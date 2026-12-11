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

r[hosts.go.composites]
In PostgreSQL, a field of a Go row struct that reads a `CREATE TYPE` composite column, or an
array of one, MUST be a struct, a pointer to one or a slice of them whose exported fields
are judged in order against the composite's fields by the Row type rules, at every depth;
`string`, `[]byte`, an interface and a type with its own `Scan` are accepted, as pgx reads
an unregistered composite as text.
Verified by: rust/crates/sqlty-wasm/tests/declared.rs::composites_unwrap_arrays_and_match_exported_fields_in_order

r[hosts.go.nested-rows]
In PostgreSQL, a field of a Go row struct, or of a struct `pgxscan` scans into, that reads a
row value of `r[sql.types.row-values]` MUST be judged as `r[hosts.go.composites]` says,
except that a `RECORD`, or an array of one, accepts only a struct, a pointer to one, a slice
of them or a type with its own `Scan` (pgx reads records in binary format only), and that an
array whose elements can be NULL into a slice of non-pointer structs is `nullable-mismatch`
(pgx cannot scan NULL into a struct). Calls of `database/sql` and sqlx keep the judging of
`r[hosts.go.drivers]`.
Status: planned (plans/2026-12-11-go-nested-rows.md)

r[hosts.go.json-rows]
In PostgreSQL, a field of a Go row struct, or of a struct `pgxscan` scans into, that reads a
JSON column whose shape `r[sql.values.json-shape]` knows and is not `string`, `[]byte`, a
`sql.Scanner` or `json.RawMessage` (pgx hands those the raw text) MUST be judged against the
shape as `encoding/json` fills it, reported as `json-shape-mismatch` with the path of each
problem. A key fills the field its `json` tag names, else the exported field, promoted from
an embedded struct too, whose name equals it ignoring case; a `json:"-"` field takes no key,
and keys no field takes are ignored. Reported: a scalar the field cannot hold (a `,string`
field takes a string), an object or array in a field of another kind, and, by sqlty's
policy since `encoding/json` then leaves the zero value without an error, a member or key
that can be `null` or missing in a field that is not a pointer, slice, map or empty
interface, and a field no key fills. An empty interface and a type with its own
`UnmarshalJSON` accept any value.
Status: planned (plans/2026-12-11-go-nested-rows.md)
