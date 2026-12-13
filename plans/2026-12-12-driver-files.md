# Driver definitions compiled like the inference rules

Requirements added: `r[hosts.drivers.files]`, `r[hosts.drivers.reference]`,
`r[hosts.drivers.behaviours]`, `r[hosts.drivers.coverage]`, `r[hosts.drivers.single-source]`,
`r[hosts.drivers.budget]`, `r[config.driver]`. D3 extended. Each stage changes the host
requirements it touches when it lands (`r[hosts.python.marker.drivers]`,
`r[hosts.python.types.drivers]`, `r[hosts.go.drivers]`, `r[hosts.typescript.types]`, and
with option 3a `r[hosts.wasm.protocol]` and `r[hosts.ffi]` gain a `drivers` operation).

## Problem

What SQLTy knows about psycopg, asyncpg, sqlx or node-postgres is written as Rust, Go and
JavaScript code in more than 20 places, so supporting a driver or one more of its methods
(gorp and gorm raw SQL, sqlx `Preparex`/`In`, Prisma and Slonik tags: `docs/vs-sqlvet.md:17`,
`docs/vs-scany-sqlx.md:38`, `docs/vs-safeql.md:58`) means editing several of them, and
nothing records where a fact came from. SQL operators and functions had the same problem and
solved it: `*.inference.toml` rules with a `reference`, `versions`, `docs` and `reasoning`,
compiled by `build.rs` into static tables, each asserted by an mdtest. Drivers get the same.

## Where driver facts live on main 1e79ec1

| Fact | Python | Go | TypeScript |
|------|--------|----|------------|
| Package, receivers | `sqlty-python/src/drivers.rs:21` `CONNECTIONS`, `:36` `RUSTMY`, `:46` `CURSORS`, `:842` `rustmy_connect`, Django `cursor`/`acquire` in `kind` | `go/analyzer/analyzer.go:682` `takesQuery` (package paths) | `npm/eslint-plugin/core.js:8` driver enum, `sqlty-wasm/src/typescript.rs:25` `Driver`, `npm/eslint-plugin/index.js:159` postgres.js `FRAGMENT_TYPES` |
| Methods that run a query | `drivers.rs:58` `methods`, `:53` `BUNDLED`, `:161` `is_raw`, SQLAlchemy `text` in `text_query`, `row_types.rs:39` runtime-helper list | `takesQuery`, `:724` `prepares`, `:1086` `rewrites` (pgx `NamedArgs`), `:1091` `isOption` | tag `targets` (user config) |
| Prefilter | `drivers.rs:135` `may_hold`, `:155` `calls_methods`, `check.rs:1652`; psycopg checks `calls.rs:412`, `compose.rs:703`, `variants.rs:1537`, `rewriter.rs:173` | none | none |
| Query and parameter arguments | `drivers.rs` `calls`: keywords `params`, `parameters`, `args`, `seq_of_args`, `param_list`; asyncpg `*args` | first `string` parameter, variadic rest | template expressions |
| Parameter shape | sequence vs mapping, rustmy lone value; messages `check.rs:612` | sqlx `Named` takes struct or map (`checkNamed`) | none |
| Placeholder styles | `check.rs:682` `%s`/`%(name)s` mixing (psycopg, rustmy, Django), `:689` Django on SQLite, `:652` SQLAlchemy dialects | sqlx `Named` `:name` and `::`: `analyzer.go:781`, `:904` and again in the engine `sqlty-wasm/src/declared.rs:384` (D3) | `sqlty-wasm/src/template.rs:214` `?` for MySQL |
| What a call returns | `drivers.rs:78` `ROWS`, `:814` `READS`, `check.rs:268` `sets_rows`, `:272` `tuple_rows_message` | `:701` `scansInto`, `:492` sqlx and scany column naming, `:715` `remaps` | none |
| Value types | `sqlty-python/src/config.rs:75` `driver_types`, `check.rs:330` `ASYNCPG_NOT_TEXT`, `:357` `mismatch`; reference driver per dialect `sqlty-sql/src/analyzer/sql_type.rs:295` `SqlType::python` | `sqlty-wasm/src/go.rs:37` `go`, `go/analyzer/types.go:36` nullable `pgtype`/`sql.Null*` | `typescript.rs:158` `postgres`, `:183` `mysql2`, `:193` `better_sqlite3`, `template.rs:866` `sent` |
| Behaviour | asyncpg untyped parameters (`check.rs:836`, `analyzer/params.rs`), `psycopg.sql` model (`compose.rs`), psycopg t-string `:l :i :q` (`template.rs:9`) | sqlx `::` escape | pg `undefined` sent as NULL |
| Accepted `driver` values | `sqlty-config/src/lib.rs:247` | none | `core.js:8` |

Go decides in host code which calls take a query and how they scan and bind, which
`r[hosts.minimal]` puts in the engine; D3 now records it.

## How other tools declare driver APIs

- sqlvet (Go) lists query-taking functions in `sqlvet.toml`: `[[sqlfunc_matchers]]` with
  `pkg_path` and rules of `func_name`, `query_arg_name`, `query_arg_pos`
  ([pkg.go.dev](https://pkg.go.dev/github.com/houqp/sqlvet)).
- CodeQL models libraries as data: YAML rows
  `sinkModel(package, type, subtypes, name, signature, ext, input, kind, provenance)`, for
  example `["database/sql", "DB", true, "Prepare", "", "", "Argument[0]", "sql-injection", "manual"]`,
  each with its provenance ([Go](https://codeql.github.com/docs/codeql-language-guides/customizing-library-models-for-go));
  Python addresses members by access path (`Member[name]`, `Argument[n]`)
  ([Python](https://codeql.github.com/docs/codeql-language-guides/customizing-library-models-for-python)).
- sqlc picks the driver by one key, `sql_package` (`pgx/v4`, `pgx/v5`, `database/sql`);
  value types per driver stay in its code and users change them with `overrides`
  (`db_type`, `go_type`, `nullable`) ([config](https://docs.sqlc.dev/en/v1.31.1/reference/config.html)).
- SafeQL names a `tag` or `wrapper` per target with `transform` and `fieldTransform`, and
  users override types (`overrides.types`); the driver itself is not described
  ([API](https://safeql.dev/api/)).
- pgtyped maps types with `typesOverrides` and leaves runtime conversion to pg-types
  ([CLI](https://pgtyped.dev/docs/cli)).

SQLTy takes sqlvet's and CodeQL's call matchers (package, receiver, method, argument
position or name) and CodeQL's provenance as `reference`; the value tables follow sqlc and
pgtyped but live in the definition instead of code. None of these tools compiles its models
into the binary or ties each entry to a test; SQLTy does both, as for the inference rules.

## Format (option 1a)

One file per driver, `rust/crates/sqlty-drivers/drivers/<language>/<driver>.driver.toml`,
compiled by `build.rs` into `$OUT_DIR/drivers.rs` (static slices, a `match` per lookup). A
crate of its own because `sqlty-config` validates `driver` and sits below `sqlty-python`,
and the Go and TypeScript tables do not belong in `sqlty-python`.

| Table | Keys | Meaning |
|-------|------|---------|
| `[driver]` | `id`, `language`, `package`, `dialects`, `rows`, `behaviours`, provenance | Who it is, the row form a plain call gives (`tuple`, `record`, `dict`, `struct`) |
| `[driver.placeholders]` | one key per dialect, `default` | Styles it binds, named as in `sqlty-sql/src/placeholders.rs`: `format`, `pyformat`, `numeric`, `qmark`, `named`, `sigil-named` |
| `[[receiver]]` | `types`, `made-by`, `via`, provenance | Classes that are a receiver, calls that return one, methods that turn one into another |
| `[[call]]` | `id`, `methods` or `functions`, `receivers`, `query`, `params`, `dest`, `many`, `returns`, `reads`, `placeholders`, `behaviours`, provenance | A method that runs a query: where its query, parameters and scan destination are (position, keyword, first `string`, variadic) |
| `[[skip-arg]]` | `types`, provenance | Argument types a call takes that are no parameter (pgx `QueryExecMode`, `sql.NamedArg`): today's `isOption` |
| `[[value]]` | `sql`, `reads`, `sends`, `null`, provenance | Host type for a SQL type (`INT8`, `INT4RANGE`, `JSONB`, `ARRAY<...>` as the engine names it), read and sent; `null` how NULL is written (`*T`, `T \| null`, `sql.NullT`) |

Provenance is `reference`, `docs`, `versions`, `reasoning`; `[driver]`, `[[receiver]]`,
`[[call]]`, `[[skip-arg]]` and `[[value]]` each carry it. The build fails on one missing,
an unknown key or behaviour, or a receiver two drivers claim.

### Python: psycopg

```toml
[driver]
id = "python.psycopg"
language = "python"
package = "psycopg"
dialects = ["postgres"]
rows = "tuple"
behaviours = ["reject-mixed-percent", "psycopg-sql-compose", "tstring-format-specs"]
placeholders.default = ["format", "pyformat"]
reference = "psycopg 3.2 documentation, Passing parameters to SQL queries"
docs = "https://www.psycopg.org/psycopg3/docs/basic/params.html"
versions = ">=3.1"
reasoning = "psycopg binds %s and %(name)s and refuses a query that mixes them."

[[receiver]]
types = ["psycopg.Connection", "psycopg.AsyncConnection", "psycopg.Cursor", "psycopg.AsyncCursor"]
made-by = ["psycopg.connect", "psycopg.Connection.connect", "psycopg.AsyncConnection.connect"]
via = ["cursor"]
reference = "psycopg 3.2 API, Connection classes and Cursor classes"
docs = "https://www.psycopg.org/psycopg3/docs/api/connections.html"
versions = ">=3.1"
reasoning = "connect returns a Connection, whose cursor() returns a Cursor; both have execute."

[[call]]
id = "python.psycopg.execute"
methods = ["execute"]
query = { position = 0, keyword = "query" }
params = { position = 1, keyword = "params", shape = "sequence-or-mapping" }
returns = "receiver"
reads = ["fetchone", "fetchall", "fetchmany", "iteration"]
reference = "psycopg 3.2 API, Cursor.execute(query, params=None, *, prepare=None, binary=None)"
docs = "https://www.psycopg.org/psycopg3/docs/api/cursors.html#psycopg.Cursor.execute"
versions = ">=3.1"
reasoning = "execute returns the cursor, so rows are read by a chained fetch or by iterating it."

[[call]]
id = "python.psycopg.executemany"
methods = ["executemany"]
query = { position = 0, keyword = "query" }
params = { position = 1, keyword = "params_seq", shape = "sequence-or-mapping" }
many = true
returns = "none"
reference = "psycopg 3.2 API, Cursor.executemany(query, params_seq, *, returning=False)"
docs = "https://www.psycopg.org/psycopg3/docs/api/cursors.html#psycopg.Cursor.executemany"
versions = ">=3.1"
reasoning = "executemany runs the query once per item of params_seq."

[[value]]
sql = "INT4RANGE"
reads = "psycopg.types.range.Range[int]"
reference = "psycopg 3.2 documentation, Adapting basic Python types, Range adaptation"
docs = "https://www.psycopg.org/psycopg3/docs/basic/pgtypes.html#range-adaptation"
versions = ">=3.1"
reasoning = "psycopg loads int4range as Range[int]."
```

An mdtest asserts what matched, as `-- rules:` does for inference rules:

````markdown
```py
import psycopg

conn = psycopg.connect("")
conn.execute("SELECT id FROM users WHERE name = %s", ("ann",))  # drivers: python.psycopg.execute
```
````

### Python: Django (placeholders per dialect)

```toml
[driver.placeholders]
default = ["format", "pyformat"]
sqlite = ["format", "pyformat", "qmark", "named"]
```

Today's `check.rs:689` exception becomes this table.

### Python: asyncpg (what differs; provenance as above)

```toml
[driver]
id = "python.asyncpg"
rows = "record"
behaviours = ["untyped-parameters"]
placeholders.default = ["numeric"]

[[call]]
id = "python.asyncpg.fetch"
methods = ["fetch"]
query = { position = 0, keyword = "query" }
params = { variadic = true, from = 1 }
returns = "rows"

[[value]]
sql = "JSONB"
reads = "str"
reasoning = "asyncpg returns json and jsonb as text unless a codec is set."
```

`check.rs:836` stays the one implementation of `untyped-parameters`; its message takes the
driver's name from `[driver]`.

### Go: sqlx

```toml
[driver]
id = "go.sqlx"
language = "go"
package = "github.com/jmoiron/sqlx"
dialects = ["postgres", "mysql", "sqlite"]
rows = "struct"
behaviours = ["lowercase-field-names", "field-mappers"]
placeholders = { postgres = ["numeric"], default = ["qmark"] }
reference = "sqlx 1.4 API, NameMapper: strings.ToLower by default"
docs = "https://pkg.go.dev/github.com/jmoiron/sqlx#pkg-variables"
versions = ">=1.3"
reasoning = "sqlx passes the query to the database driver's bindvars and names columns by NameMapper."

[[call]]
id = "go.sqlx.get"
functions = ["Get", "GetContext"]
receivers = ["*", "package"]
query = { type = "string" }
dest = { before = "query" }
params = { variadic = true }
returns = "scans-dest"
reference = "sqlx 1.4 API, func (db *DB) Get(dest interface{}, query string, args ...interface{}) error and func Get(q Queryer, dest interface{}, query string, args ...interface{}) error"
docs = "https://pkg.go.dev/github.com/jmoiron/sqlx#Get"
versions = ">=1.3"
reasoning = "Get scans one row into the argument before the query, for every sqlx receiver and the package function."

[[call]]
id = "go.sqlx.named-exec"
functions = ["NamedExec", "NamedExecContext"]
receivers = ["*", "package"]
query = { type = "string" }
params = { after = "query", shape = "struct-or-map" }
placeholders = ["named"]
behaviours = ["double-colon-escape"]
returns = "none"
reference = "sqlx 1.4 API, func (db *DB) NamedExec(query string, arg interface{}) (sql.Result, error)"
docs = "https://pkg.go.dev/github.com/jmoiron/sqlx#DB.NamedExec"
versions = ">=1.3"
reasoning = "NamedExec binds :name placeholders from a struct or map and reads :: as an escaped colon."
```

`receivers = ["*", "package"]` keeps today's match of any sqlx type with that method
(`Conn.GetContext` included). `field-mappers` names the identifiers that turn destination
checks off (`Unsafe`, `MapperFunc`, `NameMapper`, `Mapper`), and a `prepares` return
(`database/sql` `Prepare`) carries the statement's parameters to its `Stmt` calls.

### TypeScript: node-postgres values

```toml
[driver]
id = "typescript.pg"
language = "typescript"
package = "pg"
dialects = ["postgres"]
behaviours = ["undefined-is-null"]

[[value]]
sql = "INT8"
reads = "string"
null = "T | null"
reference = "pg-types 2.2, lib/textParsers.js: register(20, parseBigInteger), which returns the text"
docs = "https://github.com/brianc/node-pg-types/blob/v2.2.0/lib/textParsers.js#L113"
versions = "pg-types 2.x"
reasoning = "node-postgres returns int8 as a string so no value above 2^53 loses digits."
```

Entries are keyed by the engine's SQL type names; `sqlty-wasm/src/kind.rs` stays as the
fallback that groups types a driver treats alike, moved into `sqlty-drivers`.

### Behaviours

The closed list `compile.rs` accepts, each implemented once in the engine:
`reject-mixed-percent`, `percent-lone-value` (rustmy), `untyped-parameters` (asyncpg),
`psycopg-sql-compose`, `tstring-format-specs`, `double-colon-escape` (sqlx `Named`),
`lowercase-field-names` (sqlx), `snake-field-names` (scany), `field-mappers` (sqlx),
`undefined-is-null` (pg), `named-args-rewrite` (pgx `NamedArgs`). A new behaviour adds a
variant and its code, as an inference rule's `@` result kind does.

## Gates

- `build.rs` fails on missing provenance, an unknown key or behaviour, or a receiver two
  drivers claim (`r[hosts.drivers.reference]`).
- The engine reports the entry ids a query matched; mdtests assert them with `drivers:`,
  Go test data with `// drivers:`, `sqlty-wasm` tests by field.
  `tests/test_core_invariants.py::test_every_driver_entry_is_asserted` fails for an entry
  none asserts (`r[hosts.drivers.coverage]`).
- `scripts/check_driver_names.py` (prek hook) takes the package paths and qualified class
  names from the compiled definitions and fails when one is spelled in
  `rust/crates/*/src`, `go/analyzer`, `go/engine`, `npm/eslint-plugin` outside tests and
  the definitions. Bare method names and `pg`/`postgres` (also dialect names) are not
  matched; `sqlty-python/src/types/stdlib_table.rs`, `docs/assets/playground/*` samples and
  `sqlty.drivers.*` are exempt (`r[hosts.drivers.single-source]`).

## Hosts

| Host | Change |
|------|--------|
| CLI, `sqlty server`, `sqlty.core` | `sqlty-python` reads `sqlty_drivers` tables in place of its constants |
| WebAssembly (playground, VS Code web, ESLint) | `typescript.rs`/`go.rs` tables replaced by lookups; ESLint `driver` validated by the engine (the option schema keeps a plain string) |
| `sqlty-vet` | with 3a, one `drivers` FFI call per process and a generic matcher in place of `takesQuery`, `scansInto`, `remaps`, `prepares`, `isOption`, `rewrites` |

Parity (`r[hosts.parity]`) holds because every host reads one compiled table.

## Stages

Each stage is one PR, output identical on `tests/`, `go/analyzer/testdata` and the
real-world corpus unless it says otherwise, A/B measured.

1. Crate, format, compiler, gates; Python value tables (`driver_types`, `ASYNCPG_NOT_TEXT`).
2. Python call recognition (`drivers.rs` constants, psycopg checks, messages).
3. Go: matcher by the tables; closes D3 (deletes it and the `Status: divergent (D3)` lines).
   Adds a `go vet` benchmark over `go/analyzer/testdata` at 1x to 32x copies.
4. TypeScript and Go value tables in `sqlty-wasm`; `r[config.driver]`, which changes
   output: `sqlite3`, `aiosqlite` and `rustmy` become valid `driver` values once they have
   value entries, and `KEY_DOCS`, `docs/reference/configuration.md` say so.
5. The reference drivers per dialect (`SqlType::python`, `sql_type.rs:295`: psycopg,
   PyMySQL, `sqlite3`, DuckDB client) become value entries; ADR 0012 updated; on the SQL
   path, so `bench-ci` per-query numbers decide.
6. New drivers as definitions: gorp, `Preparex`/`In`, Prisma and Slonik; the `docs/vs-*.md`
   gap lists updated.

## Budget

Lookup is a `match` on the method name and then on the receiver class, as today. The Python
prefilter (`may_hold`, `calls_methods`) keeps one search per name, with `memmem::Finder`s
built once from the tables: on the ci project (callgrind, one thread) it costs 33.9M
instructions against 41.1M with `str::contains`, while one `aho-corasick` automaton over
all names cost 62.2M, as it visits every byte where `memmem` skips. Go adds one startup FFI call and JSON decode per process; matching stays in Go.
Measured with `make bench-ab` (per-query CPU, `python_us_per_file`, x1/x4), `bench-ci`
for stage 5, and the new `go vet` benchmark; any regression beyond noise rejects the stage
(`r[hosts.drivers.budget]`).

## Out of scope

- User-declared drivers in `sqlty.toml` (question 4).
- ESLint tag defaults per driver.
- The runtime helpers `sqlty.drivers.*` (`r[hosts.python.drivers.helpers]`).

## Risks

- A format too general to read. Mitigation: only keys the current code needs; what a table
  cannot say is a behaviour.
- Python receiver resolution (`class_of`, aliases, `NewType`) is logic, not data; it stays
  in `drivers.rs`, driven by the table.
- Moving value tables onto the SQL path (stage 5) could cost per-query time; measured.

## Open questions

1. Where the facts live.
   - a (recommended) TOML per driver, compiled by `build.rs`, plus a generated
     `docs/reference/drivers.md`: the shape of `rules/**/*.inference.toml`.
   - b A Markdown page per driver with front matter, like the rule pages: one source for
     docs and data, but 30-row value tables in YAML front matter.
2. How much moves.
   - a (recommended) Calls, parameters, row forms and value types, stages 1 to 5.
   - b Calls and parameters only; value tables stay in `typescript.rs`, `go.rs`,
     `config.rs`, `sql_type.rs`.
3. How Go gets the tables.
   - a (recommended) The engine answers them once per process (`drivers` operation in
     `sqlty-wasm` and `sqlty-ffi`); Go matches.
   - b The engine is asked per call expression: no Go matching code, one FFI call each.
   - c `build.rs` writes Go source from the definitions: no FFI call, generated Go code.
4. Users declaring their own drivers.
   - a (recommended) Not now; `[[functions]]` stays.
   - b `[[drivers]]` in `sqlty.toml` in the same format (sqlvet's `sqlfunc_matchers`,
     CodeQL's user models), later replacing `[[functions]]`.
