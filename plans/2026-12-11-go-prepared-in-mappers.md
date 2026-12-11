# Go: prepared statements, `sqlx.In` and name mappers

Requirements: `r[hosts.go.prepared]`, `r[hosts.go.in]`, `r[hosts.go.mappers]`. Builds on
`r[hosts.go.drivers]`, `r[hosts.go.drivers.dynamic]`, `r[hosts.minimal]`.

## Today (main 67845c1)

Every example below uses `testdata/schema.sql` (`users(id BIGSERIAL, email TEXT NOT NULL, name TEXT, ...)`).

```go
stmt, _ := db.Preparex(string(GetUser))          // SQL[User, func(id int64)]
var s Short                                      // struct{ ID int32 }
_ = stmt.Get(&s, "1")                            // nothing reported
px, _ := db.Preparex("SELECT id FROM nope")      // nothing reported (unknown-table missed)
named, _ := db.PrepareNamed(string(Rename))      // :name, :id
_, _ = named.Exec(WrongName{})                   // nothing reported
plain, _ := raw.Prepare("SELECT id FROM users WHERE id = $1")
_, _ = plain.Exec(1, 2)                          // nothing reported

q, args, _ := sqlx.In(`SELECT id, email FROM users WHERE id IN (?)`, ids)
_ = db.Select(&shorts, db.Rebind(q), args...)    // [dynamic-query] query is not a constant string

db.MapperFunc(strings.ToUpper)                   // every sqlx destination in the package unchecked
```

## Prepared statements (`r[hosts.go.prepared]`)

No option to choose: the statement is checked as the query it was prepared from.

```go
stmt, _ := db.Preparex(string(GetUser))
_ = stmt.Get(&s, "1")
// [param-type-mismatch] argument `id` is string, but func(id int64) expects int64
// [column-type-mismatch] column `id` is BIGINT in PostgreSQL, but probe.Short.ID is int32: use int64 or int in Go
// [column-name-mismatch] column `email` has no field in probe.Short, as sqlx names fields (`fieldname`)

px, _ := db.Preparex("SELECT id FROM nope WHERE id = $1")   // [unknown-table] at the literal
_, _ = px.Exec(1, 2)                                         // [param-count-mismatch] query takes 1 parameters, 2 given

named, _ := db.PrepareNamed(string(Rename))
_, _ = named.Exec(WrongName{})
// [param-count-mismatch] `:name` is not in the fields of probe.WrongName, as sqlx names them ...
// [param-type-mismatch] `:id` is string, but func(name *string, id int64) expects int64
```

Not checked (same limit as `database/sql` statements today): a statement in a struct field,
map or package variable, or a variable assigned from two prepare calls.

## `sqlx.In` (`r[hosts.go.in]`): decision 1

```go
ids := []int64{1, 2}
q, args, err := sqlx.In(`SELECT id, email FROM users WHERE id IN (?) AND name = ?`, ids, "ada")
q = db.Rebind(q)
var users []Short
err = db.Select(&users, q, args...)
```

**1a. Check the query at `sqlx.In`, follow it to the call (recommended).**

- `sqlx.In` query: SQL rules, `?` count against `sqlx.In`'s arguments, a slice only as an item
  of `IN (...)`.
- `db.Select`: no `dynamic-query`; `&users` checked against the query's columns.

```text
db.Select(&users, ...)                      -> [column-type-mismatch] column `id` is BIGINT in PostgreSQL, but probe.Short.ID is int32 ...
sqlx.In(`... WHERE id = ?`, ids)            -> [param-count-mismatch] a slice expands to a list, so its `?` must be in an IN (...) list
sqlx.In(`... IN (?) AND name = ?`, ids)     -> [param-count-mismatch] query takes 2 parameters, 1 given
```

`SQL[R, P]` given to `sqlx.In` is checked for SQL and destinations only; `P` keeps its own
check at the declaration (a `P` of `func(ids []int64)` there reports a mismatch with the
`bigint` placeholder, so users keep `= ANY($1)` for typed `P`).

**1b. 1a, plus `SQL[R, P]` whose `P` has a slice parameter for an `IN (?)` placeholder.**

```go
var ByIDs = sqlty.SQL[User, func(ids []int64, name string)](`SELECT id, email FROM users WHERE id IN (?) AND name = ?`)
q, args, _ := sqlx.In(string(ByIDs), []string{"a"}, "ada")
// [param-type-mismatch] argument `ids` is []string, but func(ids []int64, name string) expects []int64
```

Needs an engine notion of a list-binding placeholder (`IN (?)` judged by element type) at
the declaration and the call; more engine code, and `pgxq` cannot run such a query.

**1c. No `sqlx.In` support; the message points to `= ANY`.**

```text
db.Select(&users, q, args...)  -> [dynamic-query] query is not a constant string, so it is not checked: sqlx.In queries are not checked, use `= ANY($1)` with a slice
```

## Name mappers (`r[hosts.go.mappers]`): decision 2

```go
type Account struct {
	UserID int64 `json:"id"`
	Email  string
}
db.Mapper = reflectx.NewMapperFunc("json", strings.ToLower)
_ = db.Get(&a, `SELECT id, email FROM users WHERE id = $1`, 1)
```

**2a. Known mapper functions, per package (recommended).** `strings.ToLower`,
`strings.ToUpper`, `dbscan.SnakeCaseMapper` and the tag key are read; fields named by them.

```text
db.Mapper = reflectx.NewMapperFunc("json", strings.ToLower)   -> UserID is `id`, Email is `email`: nothing reported
db.MapperFunc(strings.ToUpper)                                  -> column `id` has no field in p.Account, as sqlx names fields (`FIELDNAME`)
db.MapperFunc(myMapper)                                         -> destinations not checked (today's behaviour)
api, _ := pgxscan.NewDBScanAPI(dbscan.WithStructTagKey("json")) then scanAPI.Get(...) -> checked with the `json` tag
```

A mapper set in another package (often `main`) is not seen, so sqlx's default is assumed there.

**2b. 2a, plus a setting for mappers sqlty cannot read or that another package sets.**

```toml
[go]
sqlx-field-names = "snake"   # lower | upper | snake | exact
```

```text
db.MapperFunc(myMapper) with sqlx-field-names = "snake" -> fields matched as `user_id`
```

A new configuration key in every host's settings (`r[hosts.parity.settings]`).

**2c. Keep skipping destinations whenever a mapper is set; document it.** No code change.

## Hosts

Only `sqlty-vet` changes; Python, TypeScript and the playground have no prepared
statements or mappers of these libraries. The analyzer keeps reading Go syntax (which
variable holds which statement or `In` query, which mapper call a package makes); the
engine counts placeholders (`Call`), judges the `IN (?)` list position and, new, maps field
names: `Row.Library` gains the mapper (`lower`, `upper`, `snake`) and fields send their Go
names, so `naming.column` and the two regexps leave `go/analyzer` (`r[hosts.minimal]`).

## Budget

No new parse: `sqlx.In` and prepared queries go through the same `Query` call as other
driver queries, once per query (the prepare call or `sqlx.In`), and statement calls reuse
that answer. Mapping field names in Rust replaces the Go regexps. Measured with
`make bench-ab` (per-query CPU) and `go test -bench` on a synthetic package of 1k, 10k
prepared calls to confirm linear scaling.

## Out of scope

Statements outside local variables, `sqlx.Named` (the `BindNamed` helpers), sqlx
`NamedStmt` built by hand, scany `API` values passed between packages, gorm and gorp (gap 16).

## Risks

- `sqlx.In` counts every `?` byte, also inside string literals; the engine counts parsed
  placeholders, so a `'?'` literal makes the two disagree. Reported as sqlx would fail.
- A JSONB `?` operator in a PostgreSQL `sqlx.In` query stays uninferred
  (`r[sql.placeholders.styles]`).
