# Go: prepared statements, `sqlx.In` and name mappers

Requirements: `r[hosts.go.prepared]`, `r[hosts.go.in]`, `r[hosts.go.mappers]`; changed
`r[hosts.go.drivers.dynamic]`; D3 extended. Builds on `r[hosts.go.drivers]`,
`r[hosts.go.helpers]`, `r[hosts.minimal]`, `r[hosts.answers]`.

Jiri chose 1a, 2a and 3a (2026-12-11) and asked to check a `sqlty:"..."` field tag:
decision 4, spec text 4a (`r[hosts.go.field-tag]`).

## Today (main 67845c1)

Examples use `go/analyzer/testdata/schema.sql` (`users(id BIGSERIAL, email TEXT NOT NULL,
name TEXT, created_at TIMESTAMPTZ NOT NULL)`) and `testdata/sqlxscany` declarations:
`GetUser` is `SQL[User, func(id int64)]` selecting `id, email, created_at`, `Rename` is
`SQL[NoRows, func(name *string, id int64)]` with `:name`, `:id`, `Short` is
`struct{ ID int32 }`, `WrongName` is `struct{ ID string; Nick *string }` (tag `db:"nick"`).

```go
stmt, _ := db.Preparex(string(GetUser))
_ = stmt.Get(&short, "1")                        // nothing reported
px, _ := db.Preparex("SELECT id FROM nope")      // nothing reported (no unknown-table)
named, _ := db.PrepareNamed(string(Rename))
_, _ = named.Exec(WrongName{})                   // nothing reported
plain, _ := raw.Prepare("SELECT id FROM users WHERE id = $1")
_, _ = plain.Exec(1, 2)                          // nothing reported

q, args, _ := sqlx.In(`SELECT id, email FROM users WHERE id IN (?)`, ids)
_ = db.Select(&shorts, db.Rebind(q), args...)    // [dynamic-query] query is not a constant string, so it is not checked

db.MapperFunc(strings.ToUpper)                   // every sqlx destination in the package unchecked
```

## Prepared statements (`r[hosts.go.prepared]`)

Checked as the query the statement was prepared from:

```go
stmt, _ := db.Preparex(string(GetUser))
_ = stmt.Get(&short, "1")
// [param-type-mismatch] argument `id` is string, but func(id int64) expects int64
// [column-type-mismatch] column `id` is BIGINT in PostgreSQL, but sqlxscany.Short.ID is int32: use int64 or int in Go
// [column-name-mismatch] column `email` has no field in sqlxscany.Short, as sqlx names fields (`fieldname`)
// [column-name-mismatch] column `created_at` has no field in sqlxscany.Short, as sqlx names fields (`fieldname`)

px, _ := db.Preparex("SELECT id FROM nope WHERE id = $1")   // [unknown-table] at the literal
_, _ = px.Exec(1, 2)                                         // [param-count-mismatch] query takes 1 parameters, 2 given

named, _ := db.PrepareNamed(string(Rename))
_, _ = named.Exec(WrongName{})
// [param-count-mismatch] `:name` is not in the fields of sqlxscany.WrongName, as sqlx names them (a `db` tag, else the lowercased name)
// [param-type-mismatch] `:id` is string, but func(name *string, id int64) expects int64
_, _ = named.Exec([]Renamed{{ID: 1}})
// [param-type-mismatch] a prepared named statement binds one struct or map, not []sqlxscany.Renamed
```

Not checked, as for `database/sql` statements today: a statement in a field, map or
package variable, one whose address is taken, or a variable assigned from anything but
prepare calls of one query.

## Prior art

- [sqlvet](https://github.com/houqp/sqlvet) (0bcecda, `pkg/vet/gosource.go`) checks every
  `database/sql` and sqlx function with a parameter named `query`, so it parses the query at
  `Preparex`, `PrepareNamed` and `sqlx.In`, and treats `Rebind`/`Rebindx` as pass-through
  (`isPassThroughFunc`): `db.Query(db.Rebind("..."))` is checked as the constant. It never
  follows a statement to its `Exec` or `Get`, counts no arguments and reads no
  destinations, so mappers do not arise; its own test marks a `sqlx.In` call
  `// sqlvet: ignore`. sqlty follows it for `Rebind` of a constant (changed in
  `r[hosts.go.in]`; `testdata/sqlxscany` line 108 then expects a check, not `dynamic-query`).
- [sqlargs](https://github.com/agnivade/sqlargs) counts PostgreSQL `$N` placeholders
  against arguments; its README names no prepared statements, `sqlx.In` or named binding.
- No static tool found reads sqlx or scany name mappers; they apply only at run time
  (sqlx `reflectx`, scany `dbscan.API`).

## Decision 1: `sqlx.In` (`r[hosts.go.in]`)

```go
ids := []int64{1, 2}
q, args, err := sqlx.In(`SELECT id, email FROM users WHERE id IN (?) AND name = ?`, ids, "ada")
q = db.Rebind(q)
var users []Short
err = db.Select(&users, q, args...)
```

### 1a. Check the query at `sqlx.In`, follow it to the call (recommended, in the spec)

```text
db.Select(&users, q, args...)                -> no dynamic-query;
                                                [column-type-mismatch] column `id` is BIGINT in PostgreSQL, but p.Short.ID is int32 ...
sqlx.In(`... WHERE id = ?`, ids)            -> [param-count-mismatch] `ids` expands to a list, so its `?` must be in a list: write IN (?)
sqlx.In(`... IN (?) AND name = ?`, ids)     -> [param-count-mismatch] query takes 2 parameters, 1 given
sqlx.In(`SELECT ... FROM nope ...`, ids)    -> [unknown-table] at the literal
sqlx.In(string(GetByIDs), ids)              -> SQL and row checked; P not compared with sqlx.In's arguments
```

A typed `P` keeps `= ANY($1)`: at its declaration, `func(ids []int64)` against an `IN (?)`
placeholder of type `bigint` is a mismatch, as today.

### 1b. 1a, plus `SQL[R, P]` with a slice parameter for an `IN (?)` placeholder

```go
var ByIDs = sqlty.SQL[User, func(ids []int64, name string)](`SELECT id, email FROM users WHERE id IN (?) AND name = ?`)
q, args, _ := sqlx.In(string(ByIDs), []string{"a"}, "ada")
// [param-type-mismatch] argument `ids` is []string, but func(ids []int64, name string) expects []int64
```

The spec adds to `r[hosts.go.in]`: "a `SQL[R, P]` whose `P` gives an `IN (?)` placeholder a
slice type MUST be judged by its element type, at the declaration and at `sqlx.In`". Needs a
list-binding placeholder in the engine; `pgxq` cannot run such a query (no `sqlx.In` there).

### 1c. No `sqlx.In` support; the message points to `= ANY`

```text
db.Select(&users, q, args...)  -> [dynamic-query] query is not a constant string, so it is not checked; for IN lists pass a slice to `= ANY($1)`
```

The spec drops `r[hosts.go.in]`; only the engine's `dynamic-query` message changes.

## Decision 2: name mappers (`r[hosts.go.mappers]`)

```go
type Account struct {
	UserID int64 `json:"id"`
	Email  string
}
_ = db.Get(&a, `SELECT id, email FROM users WHERE id = $1`, 1)
```

### 2a. Known mapper functions and tag keys, per package (recommended, in the spec)

```text
db.Mapper = reflectx.NewMapperFunc("json", strings.ToLower) -> UserID is `id`, Email is `email`: nothing reported
db.MapperFunc(strings.ToUpper)                                -> [column-name-mismatch] column `id` has no field in p.Account, as sqlx names fields (`FIELDNAME`)
db.MapperFunc(myMapper)                                       -> destinations not checked (as today)
dbAPI, _ := pgxscan.NewDBScanAPI(dbscan.WithStructTagKey("json"))
api, _ := pgxscan.NewAPI(dbAPI)
_ = api.Get(ctx, pool, &a, `SELECT id, email FROM users`)    -> checked with the `json` tag: nothing reported
```

The `:name` fields of `NamedExec` follow the same mapper. A mapper set in another package
(often `main`) is not seen, so that package's calls are checked with sqlx's default.

### 2b. 2a, plus a setting for mappers sqlty cannot read or another package sets

```toml
[go]
sqlx-field-names = "snake"   # lower (default) | upper | snake | exact
scany-field-names = "snake"
```

```text
db.MapperFunc(myMapper) with sqlx-field-names = "snake" -> UserID matched as `user_id`
```

The spec adds the keys to `spec/config.md`; every host reads them (`r[hosts.parity.settings]`).

### 2c. Keep skipping destinations whenever a mapper is set

No code change; the spec drops `r[hosts.go.mappers]` and the docs keep today's limit.

## Decision 3: where argument checks live (`r[hosts.minimal]`, D3)

`checkArgs` and `checkNamed` judge arguments in Go and write their messages there (D3).
Prepared statements and `sqlx.In` call them from new places.

### 3a. Go keeps assignability, the engine counts and writes messages (recommended, in the spec)

The analyzer sends, per argument, its parameter name, type names and whether Go assigns it
(`types.AssignableTo` and untyped constants need Go's type checker), and per `:name` the
fields or keys found; the engine reports `param-count-mismatch` and `param-type-mismatch`.
Same messages as today; about 60 lines of Go messages and counting move to Rust, closing
the argument part of D3 for pgxq calls, helpers and statements alike.

### 3b. Reuse `checkArgs` and `checkNamed` as they are

Smallest change; Go grows by the new call sites (about 80 lines) and D3 stays as is.

## Decision 4: a `sqlty:"..."` field tag (`r[hosts.go.field-tag]`)

Like `json:"..."` names a JSON key, `sqlty:"..."` names the column a field matches. No
runtime library reads it (pgx `RowToStructByName` reads only `db`; sqlx and scany read the
tag key their mapper sets), so it only tells `sqlty-vet` what the mapper does.

```go
db.MapperFunc(myMapper)                 // sqlty-vet cannot read myMapper
type Account struct {
	UserID int64  `sqlty:"user_id"`
	Email  string `sqlty:"email"`
	Cache  []byte `sqlty:"-"`
}
_ = db.Get(&a, `SELECT user_id, email, name FROM accounts WHERE user_id = $1`, 1)
```

### 4a. Check-only tag, verified where the runtime name is known (recommended, in the spec)

```text
myMapper in the package, every field tagged  -> [column-name-mismatch] column `name` has no field in p.Account (checked by sqlty tags)
myMapper, one field untagged                 -> destination not checked (as 2a)
no mapper in the package (main sets one)     -> sqlty names win: UserID matched as `user_id`
UserID int64 `db:"id" sqlty:"user_id"`        -> [column-name-mismatch] sqlty tag names `user_id`, but sqlx reads `id` from the db tag
db.MapperFunc(strings.ToUpper) + sqlty:"user_id" -> [column-name-mismatch] sqlty tag names `user_id`, but sqlx maps UserID to `USERID`
```

### 4b. Check-only tag that always wins

Same tag, never compared with the library's name: simplest, but a stale `sqlty` tag hides
the runtime error it was meant to prevent (`db:"id" sqlty:"user_id"` passes the check and
fails at run time).

### 4c. No tag of our own: use `sqlty` as the library's tag key

```go
db.Mapper = reflectx.NewMapperFunc("sqlty", strings.ToLower)     // sqlx
api, _ := pgxscan.NewAPI(must(pgxscan.NewDBScanAPI(dbscan.WithStructTagKey("sqlty"))))  // scany
```

Already covered by 2a (a constant tag key is read); the tag then drives the runtime too, so
the two cannot drift. Does not help a custom mapper function or pgx, which reads only `db`.

### Other tools

[tagliatelle](https://pkg.go.dev/github.com/ldez/tagliatelle) (golangci-lint) checks struct
tag names against a naming case per tag key (`json: camel`, `db: snake`) and per package.
[Valk Guard](https://dev.to/eitamring/how-does-a-linter-know-your-column-doesnt-exist-7ff)
matches Go models to columns by `db` tags only. Runtime mappers use their own tag key, such as
[sqlstruct](https://pkg.go.dev/github.com/kisielk/sqlstruct)'s `sql:"name"`. No checker found
reads a tag of its own that runtime code ignores, which is why 4a verifies it wherever the
runtime name is known.

## Hosts

Only `sqlty-vet` changes: Python, TypeScript and the playground have no sqlx or scany. The
analyzer keeps reading Go syntax and types (which variable holds which statement or
`sqlx.In` query, which mapper a package sets, assignability). The engine counts
placeholders, judges the `IN (?)` position (new `Call.lists`: argument indexes that expand)
and maps field names: `Row.Library` gains the mapper (`lower`, `upper`, `snake`, `exact`)
and fields send their Go names, so `naming.column` and its regexps leave `go/analyzer`.

Docs: `docs/recipes/go.md` (limits paragraph) and `docs/vs-scany-sqlx.md` (table, "Where
scany and sqlx are stronger", "What SQLTy is missing") change with the code.

## Budget

No new parse per query. Each statement call with a destination or arguments asks the engine
once, as a direct driver call does today, so work stays one query per call: linear in
calls. `sqlx.In` adds one query per `In` call. Measured with `make bench-ab` (per-query CPU)
and a synthetic Go package of 1, 2, 4, ..., 32 times the same file under `go vet`, checking
time grows at most linearly.

## Out of scope

Statements outside local variables, `sqlx.Named`/`BindNamed`, a `NamedStmt` built by hand,
scany `API` values passed between packages, gorm and gorp (gap 16).

## Risks

- `sqlx.In` counts every `?` byte, also inside string literals and comments; the engine
  counts parsed placeholders. A `'?'` literal makes sqlx fail at run time; sqlty reports the
  query as it parses.
- A JSONB `?` operator in a PostgreSQL `sqlx.In` query stays uninferred
  (`r[sql.placeholders.styles]`).
- Go's `strings.ToLower`/`ToUpper` map one rune at a time (`İD` to `id`, `ΑΣ` to `ασ`, `ß`
  unchanged); Rust's `to_lowercase` does not (`i̇d`, `ας`, `SS`). The engine maps per char
  with Go's rules, tested on these three names.

## Open questions

1. `sqlx.In`: 1a (chosen).
2. Mappers: 2a (chosen).
3. Argument checks: 3a (chosen).
4. `sqlty` field tag: 4a (recommended), 4b or 4c?
