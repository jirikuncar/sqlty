# Go: nested result structs

Requirements: `r[sql.types.row-values]`, `r[hosts.go.nested-rows]`, `r[hosts.go.json-rows]`
(new, planned); `r[hosts.go.composites]` (new, records what ships). Reads and keeps:
`r[sql.types.rows]`, `r[sql.values.json-shape]`, `r[hosts.parity]`, `r[hosts.go.drivers]`,
`r[hosts.python.sql.row-check]`, adr/0024.

## Gap, on main 67845c1

A one-to-many query read into a struct with a nested slice is not checked. Without an ORM
mapper the nesting is done by PostgreSQL, in one of three ways; all three go unchecked
today, while `CREATE TYPE` composites are checked field by field.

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

`go vet -vettool=sqlty-vet` reports nothing for any of them (run on main), though
`Post.ID` is `string` and `posts.id` is `BIGINT`. The engine types `p` as `POSTS` with no
fields, `ROW(...)` as `RECORD` with no fields, and knows the JSON shape
`[{id: integer, title: string}]`, but only Python and TypeScript judge shapes. Python
reads `p` as untyped too.

sqlx and scany prefix nesting (`p.id AS "post.id"` into `Post Post \`db:"post"\``) is
already checked, so it is not part of this.

## Variants

### A. Row values and records (pgx scans them natively)

`p` gets its row type and `ROW(a, b)` a record of its arguments; Go's existing composite
judge checks them. pgx scans both by position.

```text
ByRow:    [column-count-mismatch] composite POSTS has 3 fields, but nested.Post has 2 exported fields, scanned in order
ByRecord: [column-type-mismatch] column `posts.f1` is BIGINT in PostgreSQL, but nested.Post.ID is string: use int64 or int in Go
ByJSON:   (nothing, as today)
```

`array_agg(p)` needs `Post` to have every column of `posts` in table order and the type
registered with `conn.LoadType("posts")` and `"_posts"`, as any composite; a record, or the
row of a CTE or subquery (also a `RECORD`), needs neither.

Outer joins, the usual one-to-many case (checked against PostgreSQL 16 and pgx 5.13):

```go
var WithEmpty = sqlty.SQL[UserPosts, sqlty.NoParams](`SELECT u.id, array_agg(p) AS posts FROM users u LEFT JOIN posts p ON p.user_id = u.id GROUP BY u.id`)
```

```text
[nullable-mismatch] column `posts` can hold NULL elements, but nested.UserPosts.Posts is []nested.Post: use []*nested.Post
```

A user without posts gives `{NULL}`, which pgx cannot scan into `Post`. Fixes: `[]*Post`, or
`array_agg(p) FILTER (WHERE p.id IS NOT NULL)`. With `array_agg(ROW(p.id, p.title))` the
element is never NULL but its fields are: `ID int64` is reported as nullable.

A record into `string` is reported (`use a struct of its fields`), since pgx reads records
in binary format only; an unregistered named composite into `string` stays accepted.

Python changes too: `SELECT p FROM posts p` becomes `tuple[int, int, str]` instead of
untyped, as an `address` composite column already is; a hand-written `SQL[tuple[...]]` for
such a query may now get `stale-type`. `ROW(...)` stays `tuple[Any, ...]` in Python.

### B. A, and JSON shapes in Go (recommended)

Adds `encoding/json` rules. `json_agg(json_build_object(...))` is the usual way to nest
with pgx when the struct should not follow table order, and needs no `LoadType`. The
message follows Python's `json-shape-mismatch`:

```text
ByJSON: [json-shape-mismatch] nested.UserPosts.Posts is []nested.Post but query column `posts` builds JSON that does not fit: posts[].id is string but the query builds an integer
```

More cases, with this struct:

```go
type Post struct {
	ID     int64 `json:"id"`
	Title  string
	Rating int64
	Secret string `json:"-"`
}
```

| Query builds | Report |
|--------------|--------|
| `'title', p.title` (`TEXT NOT NULL`) | nothing: `Title` takes key `title` ignoring case |
| `'title', u.name` (`TEXT`, nullable) | `posts[].title is string but the query builds a string or null` |
| no `rating` key | `posts[].rating: nested.Post.Rating is filled by no key` |
| `'score', 1.5` | nothing: `encoding/json` ignores keys no field takes |
| `'id', p.id::text` | `posts[].id is int64 but the query builds a string` (with `json:"id,string"`: nothing) |
| no `secret` key | nothing: `json:"-"` takes no key |
| a `LEFT JOIN` with no posts | `json_agg` gives `[null]` elements on the outer side: `posts[] is nested.Post but the query builds an object or null` |

The null and missing-key cases are sqlty's policy: `encoding/json` leaves the zero value
there without an error, which is how a silent `0` or `""` gets in. Not reported: a JSON
column into `string`, `[]byte`, `json.RawMessage` or a `sql.Scanner` (pgx hands them the
raw text), `any`, and types with `UnmarshalJSON`.

### C. JSON shapes only

B without A: `array_agg(p)` and `ROW(...)` stay unchecked and table row values stay
untyped in every host. Smaller; no Python change.

## Scope

PostgreSQL only, for `SQL[R, P]` rows and `pgxscan` destinations, which pgx scans.
`database/sql` and sqlx calls keep today's judging: `lib/pq` cannot scan composites or
JSON into structs. MySQL and SQLite drivers return JSON as `[]byte`/`string` (Go type table).

## Hosts

- Engine (`sqlty-sql`): row values and records typed in the analyzer, with element
  nullability; composite fields looked up in relations too, so the catalog build copies no
  tables. The JSON judge goes next to `composite` in `sqlty-wasm/src/declared.rs`; it reuses
  the shape walk of `sqlty-python` `rows/json_shape.rs` if that can take Go fields without
  Python types, else stays one Go-specific function.
- Go analyzer: `describe` also sends each field's `json` tag (name, `-`, `,string`),
  promoted embedded fields, whether the slice element is a pointer and whether the type has
  `UnmarshalJSON` or `Scan`. Reading Go types (adr/0024); about 25 lines.
- Python, TypeScript: new types for row values through the composite mapping; no host code.
- Docs: `docs/recipes/go.md` (row values and records, `LoadType`, nesting with JSON, the
  JSON row of the type table), `docs/reference/rules/json-shape-mismatch.md` (Go).

## Budget

A row value costs one name lookup when a select item or argument is a bare name that is
not a column; records one type per argument. JSON judging walks the shape once per Go
field, linear in its size. Measured with `make bench-ab` (per-query CPU, x1 and x4) and
`sqlty-vet` on `go/example` before and after.

## Open questions

1. Variant A, B or C?
2. Report a Go field no JSON key fills, and `null` into a non-pointer field (B: yes, as
   `nullable-mismatch` and unmatched row fields are reported), or follow `encoding/json`
   and stay silent? Other tools: SafeQL infers `json_build_object` members as
   `T | null` unions (ts-safeql/safeql `generate.jsonb-build-object.test.ts`,
   `json_agg(tbl)` in `generate.aggregates.test.ts`), so TypeScript rejects a non-null or
   missing property; sqlty's Python `json-shape-mismatch` reports both. sqlc and pggen
   give JSON as `json.RawMessage`/`[]byte` and check no shape.
