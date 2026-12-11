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
- pgx options (`QueryExecMode`, `QueryResultFormats*`) may precede the rewriter
  (`conn.go`); the rewrite leaves `$N` in place and ignores arguments after the rewriter.
  Without a rewriter PostgreSQL reads `@x` as absolute value, and `@@`, `<@` are operators.
- pgx `stdlib` (`convertNamedArguments`) and lib/pq 1.12 drop `NamedValue.Name`, so
  `sql.Named` binds by position.
- mattn/go-sqlite3 1.14.53 binds a name to `:name`, `@name` and `$name` and leaves a
  missing one NULL; modernc.org/sqlite 1.64 looks names up the same way but errors on a
  missing one. With all-named arguments mattn leaves `?` NULL, modernc binds by position.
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

Schema for the examples: `CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT NOT NULL, name TEXT)`.

### What other tools do

- sqlc (PostgreSQL engine, `internal/sql/ast/a_expr.go` `isNamedParam`): `@name` is a
  shorthand for `sqlc.arg(name)` in every query; it detects the prefix `@` operator applied
  to a bare column after parsing, so `@@` and `<@` stay operators but `@delta` becomes a
  parameter. MySQL does not support the shorthand
  ([docs](https://docs.sqlc.dev/en/latest/howto/named_parameters.html)).
- sqlx 1.4 (`named.go`): a name with no struct field or map key is an error ("could not
  find name"); sqlty already reports it for sqlx's `Named` functions.
- psycopg `%(name)s` with a missing key raises `KeyError`; sqlty reports it in Python.
- pgx added `StrictNamedArgs` to catch "typos and/or forgotten arguments"
  ([jackc/pgx#1941](https://github.com/jackc/pgx/pull/1941)); plain `NamedArgs` is the
  only binding here that turns a missing name into NULL.
- No Go linter found that checks pgx `NamedArgs` (agnivade/sqlargs checks positional
  counts only; sqlvet skips them).

### 1. A `pgx.NamedArgs` key missing for a placeholder (decided: report for every form, 2026-12-11)

pgx binds NULL for a missing key without an error (only the `Strict` forms fail).

```go
conn.Exec(ctx, "UPDATE users SET name = @name WHERE email = @email",
	pgx.NamedArgs{"name": "Ada", "emial": "ada@example.com"})
conn.Exec(ctx, "UPDATE users SET name = @name WHERE id = @id",
	pgx.NamedArgs{"id": 1}) // meant: clear the name
```

| Option | First call | Second call |
|--------|------------|-------------|
| A. Report for every form (recommended) | `param-count-mismatch: @email has no value in pgx.NamedArgs (pgx binds NULL)`; the typo would update no row | reported too; written `"name": nil` to mean NULL |
| B. Report only for `StrictNamedArgs` / `StrictStructArgs` | nothing; the query silently matches `email = NULL` | nothing |

A keeps the rule that every placeholder gets an argument, as positional calls are checked;
the cost is writing `nil` explicitly. B mirrors pgx exactly and catches only what fails at
run time.

### 2. Where `@name` is a placeholder (decided: C, 2026-12-11)

```go
var Rename = sqlty.SQL[sqlty.NoRows, func(name string, email string)](
	"UPDATE users SET name = @name WHERE email = @email")
var Search = sqlty.SQL[int64, func(q string)](
	"SELECT id FROM docs WHERE tsv @@to_tsquery($1)")

conn.Exec(ctx, string(Rename), pgx.NamedArgs{"name": "Ada", "email": 1})
conn.Exec(ctx, "SELECT @delta FROM moves")// absolute value of column delta
conn.Exec(ctx, "SELECT id FROM users WHERE email = @email", pgx.NamedArgs{"email": "a"})
```

| Option | `Rename` | `Search` | `SELECT @delta` | NamedArgs call |
|--------|----------|----------|-----------------|----------------|
| A. Every Go PostgreSQL query | 2 params; `"email": 1` is `param-type-mismatch` | `@to_tsquery` read as a placeholder: false `param-count-mismatch` | false `param-count-mismatch` | checked |
| B. Only queries of calls given a rewriter | `query takes 0 parameters, but P has 2` (as today): typed pgx named queries cannot be written | operator, fine | operator, fine | checked |
| C. B, plus `SQL[R, P]` whose `P` has parameters and the query no `$N` (recommended, in the delta) | 2 params; `"email": 1` is `param-type-mismatch` | has `$1`, so operator, fine | operator, fine | checked |
| D. sqlc's rule: in every Go PostgreSQL query, `@` as a prefix on a bare name (parsed, not lexed) | 2 params, typed | `@@` is a binary operator, fine | read as a parameter, as sqlc does | checked, with pgx's lexer |

C misreads only a `SQL[R, P]` that declares parameters, uses none as `$N` and applies `@`
to a bare column, which today is already a `param-count-mismatch`. D matches sqlc and needs no `P`
heuristic, at the cost of reading `SELECT @delta` (absolute value) as a parameter.
