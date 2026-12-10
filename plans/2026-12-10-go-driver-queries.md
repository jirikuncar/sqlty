# Go driver queries without `SQL[R, P]`, and writes the database rejects

Requirements: `r[hosts.go.drivers]`, `r[hosts.go.drivers.dynamic]`, `r[hosts.go.helpers]`,
`r[hosts.go.suppression]`, `r[diagnostics.suppression]`, `r[sql.placeholders.consistent]`,
`r[sql.writes.read-only]`, `r[sql.writes.always-true]` (D11).

## Why

Python checks the query of a driver call without a marker (#2089). `sqlty-vet` checks only
`SQL[R, P]` queries, so existing Go code gets no check until every query is rewritten,
breaking `r[hosts.parity]` for the same driver call. Measured on main 1c11e7e: 13 constant
queries with unknown tables and columns, wrong `INSERT` value counts and a `--sql` marker,
passed to `database/sql`, sqlx and `NamedExec`, produce no finding.

## Stages, one PR each

1. Engine: `rejected-query` for parameters PostgreSQL deduces inconsistently through
   function arguments; mdtest section in `tests/mdtest/check/repeated_params.md`.
2. Engine: `rejected-query` for writes to non-updatable views and materialized views
   (PostgreSQL, SQLite); new `tests/mdtest/postgres/view_writes.md` and a SQLite section,
   each case checked against PostgreSQL 16 and SQLite.
3. Engine: `missing-where` for literal-only conditions; rule page updated; closes D11.
4. Go: constant queries at recognized calls (`r[hosts.go.drivers]`); the analyzer asks the
   engine's `query` operation with no declaration and reports its answer, and the engine
   compares the argument count. `go/analyzer/testdata/plain/`.
5. Go: `dynamic-query` at recognized calls; `[[functions]]` with Go paths and variadic
   arguments of `SQL[R, P]` helpers.
6. Engine + Go: `// sqlty: ignore[...]` parsed by the engine from the comments the host
   passes, with `unused-ignore`.

## Hosts

Only `sqlty-vet` changes in stages 4-6. The Go lines added are reading the call and its
constant (already found by `checkCall`) and passing comments; placeholder counting, rule
names, messages and suppression live in the engine (`r[hosts.minimal]`). Stages 1-3 reach
every host through the engine; the playground's Go example gets the same findings.

## Budget

Each constant query costs one engine `query` call, as a `SQL[R, P]` query does today:
under 100 us per query and linear in the number of calls. Measure with `make bench-ab` and
a synthetic Go package of 1,000 `db.Query` constants, before and after stage 4.

## Out of scope

gorm, gorp and other ORMs' raw-SQL methods; `sqlx.In` and `Rebind` of non-constant input;
prepared statements held in fields (already out of scope for `SQL[R, P]`).

## Risks

- New findings on existing Go projects once stage 4 ships: release note, as for #2089.
- `?` placeholders in PostgreSQL code that sqlx rebinds: read with the call's bind style.

## Open questions

1. Should a constant query at a driver call need a schema, as in Python?
   a) Yes, no diagnostics without one (recommended, matches #2089)
   b) No, check syntax without a schema
2. Severity of `dynamic-query` at driver calls?
   a) Keep `ignore` by default (recommended, it ships off today)
   b) `warn` by default for driver calls only
3. `missing-where` on `WHERE 1=1`?
   a) Report literal-only conditions, keep bare `WHERE true` (recommended)
   b) Leave as is and drop `r[sql.writes.always-true]`
