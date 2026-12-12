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
Status: planned (plans/2026-12-12-go-vet-service.md)

r[hosts.go.service]
`sqlty-vet` MUST reach the engine by starting `sqlty service VERSION`, VERSION being its own
version (as `scripts/bump_version.py` writes it, no leading `v`), with the `sqlty` that
`PATH` names, at most once per process, and ask it every question of the run over that one
process, each request naming the directory of the nearest `go.mod` above its file as its
root. It MUST NOT run a `sqlty` found through a relative `PATH` entry.
Status: planned (plans/2026-12-12-go-vet-service.md)

r[hosts.go.service.version]
When `sqlty` is missing, or `sqlty service` exits before answering, `sqlty-vet` MUST fail
each package it checks with one error and no findings, naming its own version, the version
`sqlty version` prints (or that none is on `PATH`) and how to install the matching one, for
example: `sqlty-vet 0.12.0 needs the sqlty executable 0.12.0 on PATH, found 0.11.0 (npm i -g
@sqlty/cli@0.12.0, brew install jirikuncar/sqlty/sqlty, uv tool install sqlty==0.12.0)`. Go
MUST NOT parse SQL or judge a finding itself in that case.
Status: planned (plans/2026-12-12-go-vet-service.md)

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
