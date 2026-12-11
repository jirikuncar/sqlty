# Go: nested result structs

Requirements: `r[sql.types.row-values]`, `r[hosts.go.nested-rows]`, `r[hosts.go.json-rows]`.
Reads and keeps: `r[sql.types.rows]`, `r[sql.values.json-shape]`, `r[hosts.parity]`,
`r[hosts.go.drivers]`, adr/0024.

## Gap, on main 67845c1

A one-to-many query read into a struct with a nested slice is not checked. Go has no ORM
mapper here, so the nesting is done by PostgreSQL, in one of three ways; all three go
unchecked today, while `CREATE TYPE` composites are checked field by field.

```sql
CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT NOT NULL);
CREATE TABLE posts (id BIGINT PRIMARY KEY, user_id BIGINT NOT NULL REFERENCES users (id), title TEXT NOT NULL);
```

```go
type Post struct {
	ID    string
	Title string
}

type UserPosts struct {
	ID    int64
	Posts []Post
}

var ByRow = sqlty.SQL[UserPosts, sqlty.NoParams](`SELECT u.id, array_agg(p) AS posts FROM users u JOIN posts p ON p.user_id = u.id GROUP BY u.id`)
var ByRecord = sqlty.SQL[UserPosts, sqlty.NoParams](`SELECT u.id, array_agg(ROW(p.id, p.title)) AS posts FROM users u JOIN posts p ON p.user_id = u.id GROUP BY u.id`)
var ByJSON = sqlty.SQL[UserPosts, sqlty.NoParams](`SELECT u.id, json_agg(json_build_object('id', p.id, 'title', p.title)) AS posts FROM users u JOIN posts p ON p.user_id = u.id GROUP BY u.id`)
```

`go vet -vettool=sqlty-vet` reports nothing for any of them, though `Post.ID` is `string` and
`posts.id` is `BIGINT`. The engine types `p` as `POSTS` with no fields, `ROW(...)` as
`RECORD` with no fields, and knows the JSON shape `[{id: integer, title: string}]` but only
Python and TypeScript judge shapes. Python reads `p` as untyped too.

sqlx and scany prefix nesting (`p.id AS "post.id"` into `Post Post \`db:"post"\``) is
already checked (`fieldsBy`), so it is not part of this.

## Variants

### A. Row values and records (pgx scans them natively)

`p` gets the table's row type and `ROW(a, b)` a record of its arguments; Go's existing
composite judge then checks them. pgx scans both by position (`CompositeCodec`,
`RecordCodec`, record arrays are registered by default in pgx v5.13).

```text
ByRow:    [column-count-mismatch] composite POSTS has 3 fields, but nested.Post has 2 exported fields, scanned in order
ByRecord: [column-type-mismatch] column `posts.f1` is BIGINT in PostgreSQL, but nested.Post.ID is string: use int64 or int in Go
ByJSON:   (nothing, as today)
```

`array_agg(p)` needs `Post` to have every column of `posts` in table order, as pgx requires,
and the table's type registered with `conn.LoadType("posts")` and `"_posts"`, as for any
composite; a record needs neither.
Python changes too: `SELECT p FROM posts p` becomes `tuple[int, int, str]` instead of
untyped, as an `address` composite column already is.

### B. A, and JSON shapes in Go (recommended)

Adds `encoding/json` rules on top of A. `json_agg(json_build_object(...))` is the usual way
to nest with pgx when the struct should not follow table order.

```text
ByJSON: [json-shape-mismatch] column `posts` builds JSON that nested.UserPosts.Posts cannot hold: posts[].id is an integer, but nested.Post.ID is string
```

More cases B reports:

```go
type Post struct {
	ID     int64  `json:"id"`
	Title  string
	Rating int64
}
```

| Query builds | Report |
|--------------|--------|
| `'title', p.title` (`TEXT NOT NULL`) | nothing: `Title` takes key `title` ignoring case |
| `'title', u.name` (`TEXT`, nullable) | `posts[].title can be null, but nested.Post.Title is string` |
| no `rating` key | `nested.Post.Rating is filled by no key of posts[]` |
| `'score', 1.5` | nothing: `encoding/json` ignores keys no field takes |
| `'id', p.id::text` | `posts[].id is a string, but nested.Post.ID is int64` |

Not reported: `json.RawMessage`, `any`, `map[string]any` and types with `UnmarshalJSON`.

### C. JSON shapes only

B without A: leaves `array_agg(p)` and `ROW(...)` unchecked. Smaller, but table row
values stay untyped in every host.

## Hosts

- Engine (`sqlty-sql`): `p` and `ROW(...)` typed in the analyzer; composite fields looked up
  in relations too, so the catalog build does not copy tables. JSON judging in
  `sqlty-wasm/src/declared.rs`, next to `composite`.
- Go: `describe` also sends each field's `json` tag and whether the type has
  `UnmarshalJSON` (reading Go types, adr/0024); about 10 lines.
- Python and TypeScript: new types for `p`/`ROW(...)` through the existing composite
  mapping; no host code.
- Playground: same engine, same answers.

## Budget

A row value costs one relation lookup when the select item is a bare name that is a
relation; records one type per argument. JSON judging walks the shape once per Go field
(linear in shape size). Measured with `make bench-ab` (per-query CPU, x1 and x4) and the Go
analyzer on `go/example` before/after.

## Out of scope

- `database/sql` with `lib/pq` cannot scan composites at all; judged as today.
- `to_json(p)` / `row_to_json(p)` shapes come from the same row types and are covered by
  the JSON part, nothing more.
- MySQL and SQLite have no row values; only their JSON builders (shape already known).

## Open questions

1. Variant A, B or C?
2. Should a struct field no JSON key fills be reported (B proposes yes, as a row field no
   column fills is)?
