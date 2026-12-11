# Named arguments in Go

Requirements: `r[hosts.go.placeholders.pgx]`, `r[hosts.go.drivers.named]`,
`r[hosts.go.drivers.sql-named]`; changes `r[hosts.go.drivers]`. Read and still true:
`r[hosts.go.helpers]`, `r[hosts.go.drivers.dynamic]`, `r[hosts.minimal]` (D3),
`r[sql.placeholders.styles]`.

## Today (main 67845c1)

```go
var ByEmail = sqlty.SQL[sqlty.NoRows, func(email string)]("DELETE FROM users WHERE email = @email")
// param-count-mismatch: query takes 0 parameters, but P func(email string) has 1

conn.Exec(ctx, "SELECT oops FROM userz WHERE email = @email", pgx.NamedArgs{"email": "ada"}) // nothing
conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", pgx.StrictNamedArgs{"emial": "ada"}) // nothing
conn.Exec(ctx, string(ByEmail), pgx.NamedArgs{"email": 1})                       // nothing
db.Exec("SELECT id FROM users WHERE email = $1", sql.Named("email", "ada"), sql.Named("x", 1)) // nothing
```

## Driver facts

- pgx v5.13 `named_args.go`: `NamedArgs` rewrites `@name` (letter or `_`, then letters,
  digits, `_`; strings, quoted identifiers, dollar quotes and comments skipped) to `$N` in
  order of first use; a missing key binds nil, extra keys are ignored. `StrictNamedArgs`
  errors on both. `StructArgs`/`StrictStructArgs` take exported fields by `db` tag (up to
  the first comma, `-` skips) else the Go field name, and skip embedded structs.
- pgx `stdlib`: `convertNamedArguments` drops `NamedValue.Name`, so `sql.Named` binds by
  position.
- mattn/go-sqlite3 1.14.53 binds a name to `:name`, `@name` and `$name`; modernc.org/sqlite
  1.64 looks the name up the same way.
- go-sql-driver/mysql 1.11: "mysql: driver does not support the use of Named Parameters".

## Hosts

- Engine (`sqlty-sql`): a `pgx_names` placeholder style (`@name` only, PostgreSQL), chosen
  per query by the Go host (`Asked`), so Python, TypeScript and the playground's Python stay
  unchanged.
- Engine (`sqlty-wasm` `declared.rs`): `Call` gains the named binding (`sqlx`, `pgx`,
  `pgx-strict`, `sql`) and the names given; the engine reports missing, extra and unbound
  names with its messages, as it does for counts today.
- Go analyzer: recognize the rewriter types and `sql.Named`, collect names (map literal
  keys, struct fields with pgx's naming), pass them; compare value types with `P` through
  the existing `checkNamed` loop (Go type assignability needs `go/types`). Net Go lines
  should stay flat: `rewrites` and the `isOption` special case go away.
- Playground Go example: same engine, no change beyond the shared code.
- Docs: `docs/recipes/go.md` sections on plain queries and `database/sql`.

## Tests

`go/analyzer/testdata/named/named.go` (pgx), `testdata/sqlite` and `testdata/mysql`
(`sql.Named`), `testdata/databasesql` (PostgreSQL positional), `rust/crates/sqlty-wasm/tests/declared.rs`
(engine judging), `rust/crates/sqlty-sql/tests/placeholders.rs` (`@name` scan cases:
`@>`, `@ -1`, `'@x'`, `$$@x$$`, `-- @x`, repeated names).

## Budget

The extra style is one more branch on `@` in the linear placeholder scan, and only for Go
PostgreSQL queries. Measured: `make bench-ab` (per-query CPU) and `sqlty-vet` wall time on
`go/analyzer/testdata` and a synthetic 1,000-query package, main vs branch, interleaved.

## Out of scope

`sql.Out`, sqlx `PrepareNamed`/`In` (gap 15), pgx `QueryRewriter`s other than the four,
names held in a map variable (SQL still checked, names not).

## Open questions

1. A `pgx.NamedArgs` key missing for a placeholder binds NULL without an error. Report it
   (recommended: almost always a typo) or only for the `Strict` forms?
2. Read `@name` as a placeholder in every Go PostgreSQL query (recommended: `SQL[R, P]`
   declarations can name pgx parameters), or only at calls given `NamedArgs` (declarations
   with `@name` keep failing)?
