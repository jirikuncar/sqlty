# Go: prepared statements, `sqlx.In` and name mappers

Requirements: `r[hosts.go.drivers.destinations]`, `r[hosts.go.prepared]` and `.unknown`,
`r[hosts.go.in]`, `.result` and `.rebind`, `r[hosts.go.mappers]`, `.sqlx`, `.scany`,
`.unknown` and `.tagged`; changed `r[hosts.go.drivers.dynamic]`; D11.

Chosen on 2026-12-11: check the query at `sqlx.In` and follow it to its call; read known
mapper functions per package; judge arguments in the engine; read `db` tags, no `sqlty`
tag. Open: how far to judge the destination of a constant query ([below](#open-question)).

## Today (main 962f95a7, `go vet` with a built `sqlty-vet`)

The schema is `go/analyzer/testdata/schema.sql`.

```go
type User struct { ID int64; Email string }
type Short struct { ID int32 }
type WrongName struct { ID string; Nick *string `db:"nick"` }
var GetUser = sqlty.SQL[User, func(id int64)](`SELECT id, email FROM users WHERE id = $1`)
var Rename = sqlty.SQL[sqlty.NoRows, func(name *string, id int64)](`UPDATE users SET name = :name WHERE id = :id`)

stmt, _ := db.Preparex(string(GetUser))
_ = stmt.Get(&short, "1")                          // nothing
px, _ := db.Preparex("SELECT id FROM nope")        // nothing
named, _ := db.PrepareNamed(string(Rename))
_, _ = named.Exec(WrongName{})                     // nothing
plain, _ := raw.Prepare("SELECT id FROM users WHERE id = $1")
_, _ = plain.Exec(1, 2)                            // nothing
q, args, _ := sqlx.In(`SELECT id FROM nope WHERE id = ?`, ids)   // nothing
_ = db.Select(&shorts, db.Rebind(q), args...)      // [dynamic-query] false report
_ = db.Get(&short, db.Rebind("SELECT id FROM nope WHERE id = ?"), 1) // [dynamic-query] false report
_ = db.Get(&short, `SELECT id, email FROM users WHERE id = $1`, 1)   // nothing: no field for `email`
db.MapperFunc(anything)                            // no sqlx destination in the package is judged
api, _ := pgxscan.NewAPI(dbAPI)
_ = api.Get(ctx, pool, &short, string(GetUser), 1) // nothing: destination not judged
```

A statement of `database/sql` prepared from a `SQL[R, P]` already has its arguments checked.

## Prepared statements

```go
stmt, _ := db.Preparex(string(GetUser))
_ = stmt.Get(&short, "1")
// [param-type-mismatch] argument `id` is string, but func(id int64) expects int64
// [column-type-mismatch] column `id` is BIGINT in PostgreSQL, but p.Short.ID is int32: use int64 or int in Go
// [column-name-mismatch] column `email` has no field in p.Short, as sqlx names fields (`fieldname`)

px, _ := db.Preparex("SELECT id FROM nope WHERE id = $1") // [unknown-table]
_, _ = px.Exec(1, 2)                                      // [param-count-mismatch] query takes 1 parameters, 2 given

named, _ := db.PrepareNamed(string(Rename))
_, _ = named.Exec(WrongName{})
// [param-count-mismatch] `:name` is not in the fields of p.WrongName, as sqlx names them (a `db` tag, else the lowercased name)
// [param-type-mismatch] `:id` is string, but func(name *string, id int64) expects int64
_, _ = named.Exec([]Renamed{{ID: 1}})
// [param-type-mismatch] a prepared named statement binds one struct or map, not []p.Renamed

_ = tx.Stmtx(stmt).Get(&user, 1)                          // checked as stmt
s.stmt, _ = db.Preparex(string(GetUser))                  // a field: its calls are not checked
```

## `sqlx.In`

```go
q, args, err := sqlx.In(`SELECT id, email FROM users WHERE id IN (?) AND name = ?`, ids, "ada")
q = db.Rebind(q)
err = db.Select(&shorts, q, args...)
// [column-type-mismatch] column `id` is BIGINT in PostgreSQL, but p.Short.ID is int32: use int64 or int in Go
// [column-name-mismatch] column `email` has no field in p.Short, as sqlx names fields (`fieldname`)

sqlx.In(`SELECT id FROM users WHERE id = ?`, ids)
// [param-count-mismatch] `ids` expands to a list, so its `?` must be in a list: write IN (?)
sqlx.In(`SELECT id FROM users WHERE id IN (?)`, &ids)
// [param-type-mismatch] `&ids` is *[]int64, and sqlx.In panics on a pointer to a slice: pass the slice
sqlx.In(`SELECT id FROM users WHERE id IN (?) AND name = ?`, ids)
// [param-count-mismatch] query takes 2 parameters, 1 given
db.Get(&short, db.Rebind("SELECT id FROM nope WHERE id = ?"), 1)
// [unknown-table] table `nope` is not defined in the schema
```

A typed query keeps `= ANY($1)` for lists: `func(ids []int64)` for `IN (?)` stays a
mismatch at its declaration.

## Name mappers

```go
type Account struct {
	UserID int64 `json:"id"`
	Email  string
}
_ = db.Get(&a, `SELECT id, email FROM users WHERE id = $1`, 1)
```

| The package sets | Reported |
|------------------|----------|
| nothing | column `id` has no field in p.Account, as sqlx names fields (`fieldname`) |
| `db.Mapper = reflectx.NewMapperFunc("json", strings.ToLower)` | nothing |
| `db.MapperFunc(strings.ToUpper)` | column `id` has no field, as sqlx names fields (`FIELDNAME`); `email` fits a `DB` with the default names |
| `db.MapperFunc(myMapper)`, fields without `db` tags | nothing, not judged |
| `db.MapperFunc(myMapper)`, every field with a `db` tag | judged by the tags |

`pgxscan.NewDBScanAPI(dbscan.WithStructTagKey("json"))` given to `pgxscan.NewAPI` does the
same for that `API`'s calls.

## Open question

How far to judge the destination of a constant query (`r[hosts.go.drivers.destinations]`)?
Queries given to `sqlx.In` are mostly constants, and today only a `SQL[R, P]` has its
destination judged.

```go
type Row struct { ID int32; Name string }
_ = db.Get(&row, `SELECT id, name, email FROM users WHERE id = $1`, 1)
```

| Option | Reported |
|--------|----------|
| A. As for `SQL[R, P]` (recommended, in the spec) | no field for `email`; `name` can be NULL; `id` is BIGINT but int32 |
| B. Only what fails for some row whatever the values fit | no field for `email`; `name` can be NULL |
| C. Not judged | nothing; `sqlx.In`, statements and mappers judge only `SQL[R, P]` destinations |

No option reports `redundant-optional`, since one struct may serve several queries. A gives one set of rules for typed and constant queries, but also reports an `int32` for a
`BIGINT`, which `database/sql` converts until a value is too large. A project that wants B
sets `column-type-mismatch` to `ignore`.

## Design

Calls are matched by the driver definitions (`r[hosts.drivers.single-source]`), so Go
names no driver. New entries in `sqlx.driver.toml`, with provenance:

| Entry | Calls | Declares |
|-------|-------|----------|
| `go.sqlx.prepare` | `Preparex`, `PreparexContext` | `prepares` |
| `go.sqlx.prepare-named` | `PrepareNamed`, `PrepareNamedContext` | `prepares`, `named-params` |
| `go.sqlx.statement`, `.statement-get`, `.statement-select` | `Stmt`'s calls | `runs-prepared`, `dest` |
| `go.sqlx.named-statement`, `-get`, `-select` | `NamedStmt`'s calls | `runs-prepared`, `named-params`, `dest` |
| `go.sqlx.transaction-statement` (and one in `database-sql`) | `Tx.Stmtx`, `Tx.NamedStmt`, `Tx.Stmt` and their `Context` forms | new `returns-statement` |
| `go.sqlx.in` | `sqlx.In` | new `expands-lists` |
| `go.sqlx.rebind` | `Rebind` | new `rebinds` |

`mappers` becomes tables of the functions that set a mapper, the functions known by name
(`lower`, `upper`, `snake`) and the names that make a package unreadable, and
`scany.driver.toml` gains the `API` options.

The analyzer keeps what needs `go/types`: which variable holds which statement or query,
which mapper a package sets, field names and tags, and whether Go assigns an argument. The
engine counts, finds the `IN (?)` position (`Call.lists`, the arguments that expand), maps
names (`Row.Library` gains the mapper) and writes every message, so `checkArgs`,
`checkNamed` and the snake-case regexps leave Go.

## Stages

Each is a pull request.

1. Arguments judged in the engine, same messages: closes D11.
2. Destinations of constant queries.
3. Prepared statements.
4. `sqlx.In` and `Rebind`.
5. Mappers and tags.

`docs/recipes/go.md` (limits) and `docs/vs-scany-sqlx.md` (table, gap lists) change with
stages 3 to 5. Tests: `go/analyzer/testdata/{prepared,in,mappers}`, and
`rust/crates/sqlty-wasm/tests/declared.rs` for each engine judgment.

## Hosts and budget

Only `sqlty-vet` changes: no other host reads sqlx or scany. The playground's analyzer
shares the code but offers neither import. No query is parsed twice: a call with a
destination asks the engine once, as today, and `sqlx.In` asks once itself. Measured with
`make bench-go-vet`, and with one package holding 1, 2, 4, ..., 32 copies of a file, whose
time grows at most linearly.

## Prior art

- [sqlvet](https://github.com/houqp/sqlvet) checks the SQL at `Preparex`, `PrepareNamed`
  and `sqlx.In` and passes through `Rebind`; it follows no statement, counts no argument
  and reads no destination or mapper.
- [sqlargs](https://github.com/agnivade/sqlargs) counts `$N` placeholders against arguments;
  its README names none of the calls here.

## Risks

- `sqlx.In` counts every `?` byte, also in strings and comments (sqlx 1.4.0 `bind.go`);
  the engine counts parsed placeholders, so a `'?'` literal that fails at run time is
  missed.
- PostgreSQL's JSONB `?` operator in an `sqlx.In` query stays uninferred
  (`r[sql.placeholders.styles]`).
- Go's `strings.ToLower` and `ToUpper` map one rune at a time (`İD` to `id`, `ß` kept);
  Rust's can give several characters, so the engine needs Unicode's simple case mapping,
  tested on such names.
- `jiri/project-thread-mhv4gy` (Prisma and Slonik) also adds behaviours and definition
  keys: conflicts in `compile.rs`, `src/lib.rs` and `drivers/README.md` are additive.

## Out of scope

`sqlx.Named` and `BindNamed`, a `NamedStmt` built by hand, scany `API` values passed
between packages, gorm and gorp.
