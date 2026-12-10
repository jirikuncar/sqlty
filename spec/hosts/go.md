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

r[hosts.go.one-line]
A finding's text MUST be one line, because query text is untrusted and CI systems run
workflow commands from output lines ([adr/0001](../../adr/0001-checking-never-runs-user-code.md)).
Verified by: go/analyzer/analyzer_test.go

## Driver calls

r[hosts.go.drivers]
With a schema, a constant query (a string literal, a named constant, or a concatenation of
constants) passed to a recognized call MUST be checked against the schema like a
`SQL[R, P]` query, without a marker and without `R` or `P`: the SQL rules, and the number
of arguments against the query's placeholders (`param-count-mismatch`). Recognized calls
are those `sqlty-vet` checks for `SQL[R, P]` today: `database/sql`, pgx v5 (`Query`,
`QueryRow`, `Exec`, `Batch.Queue`), sqlx and scany. sqlx's `Named` functions bind
`:name` placeholders, the others numbered ones. Without a schema such a query MUST produce
no diagnostics.
Status: planned (plans/2026-12-10-go-driver-queries.md)

r[hosts.go.drivers.dynamic]
A query passed to a recognized call or registered helper that is not a constant MUST be
reported as `dynamic-query`, at the argument, under that rule's severity.
Status: planned (plans/2026-12-10-go-driver-queries.md)

r[hosts.go.helpers]
A function or method listed in `[[functions]]` by its Go path (`example.com/app/db.Run`,
or `example.com/app/db.Store.Run` for a method) MUST be a recognized call: its
`query-param` argument is the query, and the arguments of its variadic parameter, if any,
are the query's arguments. A function whose parameter is `sqlty.SQL[R, P]` followed by a
variadic parameter MUST have those arguments checked against `P`, like `pgxq`.
Status: planned (plans/2026-12-10-go-driver-queries.md)

r[hosts.go.suppression]
`// sqlty: ignore[rule, ...]` on a line MUST suppress the named rules for findings on that
line, and `// sqlty: ignore` all rules; a comment that suppresses nothing MUST be reported
as `unused-ignore`. The engine parses the comment; the host passes the comments it reads.
Status: planned (plans/2026-12-10-go-driver-queries.md)
