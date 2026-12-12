# Driver files compiled like the inference rules

Requirements added: `r[hosts.drivers.files]`, `r[hosts.drivers.reference]`,
`r[hosts.drivers.behaviours]`, `r[hosts.drivers.coverage]`, `r[hosts.drivers.single-source]`,
`r[hosts.drivers.budget]`, `r[config.driver]`. Changed to cite them:
`r[hosts.python.marker.drivers]`, `r[hosts.python.types.drivers]`, `r[hosts.go.drivers]`,
`r[hosts.typescript.types]`.

## Problem

What SQLTy knows about psycopg, asyncpg, sqlx or node-postgres is written as Rust and Go
code in 14 places, so adding a driver (gorp, Prisma, Slonik, `Preparex` in the open gap
branches) means editing several of them, and nothing says where a fact came from. SQL
operators and functions had the same problem and solved it: `*.inference.toml` rules with a
`reference`, `versions`, `docs` and `reasoning`, compiled by `build.rs` into static
tables, each asserted by an mdtest. Drivers get the same.

## Where driver facts live on main 1e79ec1

| Fact | Python | Go | TypeScript |
|------|--------|----|------------|
| Package, classes, constructors of a receiver | `sqlty-python/src/drivers.rs:21` `CONNECTIONS`, `:36` `RUSTMY`, `:46` `CURSORS`, `:842` `rustmy_connect`, Django `cursor`/`acquire` in `kind` | `go/analyzer/analyzer.go:682` `takesQuery` (package paths) | `npm/eslint-plugin/core.js:8` driver enum, `sqlty-wasm/src/typescript.rs:25` `Driver` |
| Methods that run a query | `drivers.rs:58` `methods`, `:53` `BUNDLED`, `:57` `BUNDLED_ASYNCPG`, `:161` `is_raw`, SQLAlchemy `text` in `text_query`, `row_types.rs:40` helper list | `takesQuery`, `:724` `prepares`, `:1086` `rewrites` (pgx `NamedArgs`), `:1091` `isOption` | tag `targets` (user config) |
| Prefilter | `drivers.rs:135` `may_hold`, `:155` `calls_methods` | none | none |
| Query and parameter arguments | `drivers.rs` `calls` keywords `params`/`parameters`/`args`/`seq_of_args`/`param_list`, asyncpg `*args` | first `string` parameter, variadic rest | template expressions |
| Parameter shape | `drivers.rs` sequence vs mapping, rustmy lone value; `check.rs:617` messages | sqlx `Named` takes struct/map (`checkNamed`) | none |
| Placeholder styles | `check.rs:682` `%s`/`%(name)s` mixing for psycopg, rustmy, django | `:904` sqlx `Named` binds `:name`, `:781` `::` escape (D3) | `sqlty-wasm/src/template.rs:214` `?` for MySQL |
| What a call returns | `drivers.rs:78` `ROWS`, `:814` `READS`, `check.rs:268` `sets_rows`, `:272` `tuple_rows_message` | `:701` `scansInto`, `:492` sqlx and scany column naming, `:715` `remaps` | none |
| Value types per kind | `sqlty-python/src/config.rs:75` `driver_types`, `check.rs:330` `ASYNCPG_NOT_TEXT`, `:357` `mismatch`, `sqlty-sql/src/analyzer/sql_type.rs:63` reference drivers per dialect | `sqlty-wasm/src/go.rs:37` `go`, `go/analyzer/types.go:36` nullable `pgtype`/`sql.Null*` | `typescript.rs:158` `postgres`, `:183` `mysql2`, `:193` `better_sqlite3`, `template.rs:866` `sent` |
| Behaviour | asyncpg untyped parameters (`check.rs:836`, `analyzer/params.rs`), `psycopg.sql` model (`compose.rs`), psycopg t-string `:l :i :q` (`template.rs:9`) | sqlx `::` escape | pg `undefined` sent as NULL |
| Accepted `driver` values | `sqlty-config/src/lib.rs:247` | none | `core.js:8` |

Go holds four of these as host code (`takesQuery`, `scansInto`, `remaps`, `isOption`), which
`r[hosts.minimal]` already rules out.

## How other tools declare driver APIs

- sqlvet (Go) lists query-taking functions in `sqlvet.toml`: `[[sqlfunc_matchers]]` with
  `pkg_path` and rules of `func_name`, `query_arg_name`, `query_arg_pos`
  ([pkg.go.dev](https://pkg.go.dev/github.com/houqp/sqlvet)).
- CodeQL models libraries as data: YAML rows
  `sinkModel(package, type, subtypes, name, signature, ext, input, kind, provenance)`, for
  example `["database/sql", "DB", true, "Prepare", "", "", "Argument[0]", "sql-injection", "manual"]`,
  with a provenance per row ([Go](https://codeql.github.com/docs/codeql-language-guides/customizing-library-models-for-go));
  Python addresses members by access path (`Member[name]`, `Argument[n]`)
  ([Python](https://codeql.github.com/docs/codeql-language-guides/customizing-library-models-for-python)).
- sqlc picks the driver by one key, `sql_package`: `pgx/v4`, `pgx/v5` or `database/sql`;
  value types per driver stay in its code, users change them with `overrides`
  (`db_type`, `go_type`, `nullable`) ([config](https://docs.sqlc.dev/en/v1.31.1/reference/config.html)).
- SafeQL names tags per connection (`tagName`, `transform`, `fieldTransform`) and lets users
  override types (`overrides.types`); the driver itself is not described
  ([API](https://safeql-kxpskh2ay-safeql.vercel.app/api/index.html)).
- pgtyped maps types with `typesOverrides` (Postgres type to TypeScript type) and leaves
  runtime conversion to pg-types ([CLI](https://pgtyped-1t7hdi9s5-adel-salakhs-projects.vercel.app/docs/cli)).

SQLTy takes sqlvet's and CodeQL's call matchers (package, receiver type, method, argument
position or name) and CodeQL's provenance as `reference`; the value tables follow sqlc and
pgtyped but live in the driver file instead of code. None of these tools compiles its models
into the binary or ties each entry to a test; SQLTy does both, as for the inference rules.

## Format

One file per driver, `rust/crates/sqlty-drivers/drivers/<language>/<driver>.driver.toml`.
A new crate keeps `sqlty-python`, `sqlty-wasm` and `sqlty-ffi` depending on one table without
a dependency on each other. `build.rs` compiles every file into `$OUT_DIR/drivers.rs`:
static slices, a `match` per lookup, interned ids. Keys:

| Table | Key | Meaning |
|-------|-----|---------|
| `[driver]` | `id`, `language`, `package`, `dialects`, `reference`, `docs`, `versions`, `reasoning` | Who it is and where its facts come from |
| | `placeholders` | Styles it binds: `format`, `pyformat`, `qmark`, `named`, `numeric`, `dollar-named` (`placeholders.rs` names) |
| | `behaviours` | Named behaviours the engine implements (below) |
| | `rows` | Row form a plain call gives: `tuple`, `record`, `dict`, `struct` |
| `[[receiver]]` | `types`, `made-by`, `via` | Classes that are a receiver, calls that return one, methods that turn one into another (`cursor`, `acquire`) |
| `[[call]]` | `id`, `methods` or `functions`, `query`, `params`, `many`, `returns`, `reads` | A method that runs a query: argument of the query and of its parameters (position or keyword), whether it repeats per row, what it returns and which chained call reads rows |
| `[[value]]` | `kind`, `reads`, `sends`, `nullable` | Host type for a value kind (`sqlty-wasm/src/kind.rs`), as read and as sent, and how NULL is written |

Every entry carries `reference`, `docs`, `versions`, `reasoning`; the build fails on one
missing, on an unknown key or behaviour, and on two drivers claiming the same receiver.

### Python: psycopg

```toml
[driver]
id = "python.psycopg"
language = "python"
package = "psycopg"
dialects = ["postgres"]
placeholders = ["format", "pyformat"]
behaviours = ["reject-mixed-percent", "psycopg-sql-compose", "tstring-format-specs"]
rows = "tuple"
reference = "psycopg 3.2 documentation, Passing parameters to SQL queries"
docs = "https://www.psycopg.org/psycopg3/docs/basic/params.html"
versions = ">=3.1"
reasoning = "psycopg binds %s and %(name)s and refuses a query that mixes them."

[[receiver]]
types = ["psycopg.Connection", "psycopg.AsyncConnection", "psycopg.Cursor", "psycopg.AsyncCursor"]
made-by = ["psycopg.connect", "psycopg.Connection.connect", "psycopg.AsyncConnection.connect"]
via = ["cursor"]

[[call]]
id = "python.psycopg.execute"
methods = ["execute"]
query = { position = 0, keyword = "query" }
params = { position = 1, keyword = "params", shape = "sequence-or-mapping" }
returns = "cursor"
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
kind = "range<int>"
reads = "psycopg.types.range.Range[int]"
reference = "psycopg 3.2 documentation, Adapting basic Python types, Range adaptation"
docs = "https://www.psycopg.org/psycopg3/docs/basic/pgtypes.html#range-adaptation"
versions = ">=3.1"
reasoning = "psycopg loads int4range and int8range as Range[int]."
```

Today's mdtests keep passing; `tests/mdtest/check/driver_params.md` gains a
`<!-- driver: python.psycopg.execute -->` line on the case that asserts the entry.

### Python: asyncpg (what differs)

```toml
[driver]
id = "python.asyncpg"
placeholders = ["numeric"]
behaviours = ["untyped-parameters"]
rows = "record"

[[call]]
id = "python.asyncpg.fetch"
methods = ["fetch"]
query = { position = 0, keyword = "query" }
params = { variadic = true, from = 1 }
returns = "rows"

[[value]]
kind = "json"
reads = "str"
reasoning = "asyncpg returns json and jsonb as text unless a codec is set."
```

`check.rs:836` stays the one implementation of `untyped-parameters`; the message names the
driver from `[driver]`, so it reads the same as today.

### Go: sqlx

```toml
[driver]
id = "go.sqlx"
language = "go"
package = "github.com/jmoiron/sqlx"
placeholders = ["numeric", "qmark"]
rows = "struct"
behaviours = ["lowercase-field-names"]

[[call]]
id = "go.sqlx.get"
functions = ["DB.Get", "DB.GetContext", "Tx.Get", "Tx.GetContext", "Get", "GetContext"]
query = { type = "string" }
params = { variadic = true }
returns = "scans-first-argument"
reference = "sqlx 1.4 API, func (db *DB) Get(dest interface{}, query string, args ...interface{}) error"
docs = "https://pkg.go.dev/github.com/jmoiron/sqlx#DB.Get"
versions = ">=1.3"
reasoning = "Get scans one row into dest, naming columns by NameMapper, strings.ToLower by default."

[[call]]
id = "go.sqlx.named-exec"
functions = ["DB.NamedExec", "DB.NamedExecContext", "Tx.NamedExec", "Tx.NamedExecContext"]
query = { type = "string" }
params = { position = 1, shape = "struct-or-map" }
placeholders = ["colon-named"]
behaviours = ["double-colon-escape"]
returns = "none"
```

The engine answers the compiled Go tables once (`drivers` operation of `sqlty-wasm` and
`sqlty-ffi`); `sqlty-vet` matches `fn.Pkg().Path()`, the receiver and the name against
them, so `takesQuery`, `scansInto`, `isOption`, `rewrites` and the sqlx messages leave
`analyzer.go`, which closes the rest of D3. The `[[functions]]` config entries
(`r[hosts.go.functions]`) stay separate: they name the project's own helpers.

### TypeScript: node-postgres values

```toml
[driver]
id = "typescript.pg"
language = "typescript"
package = "pg"
dialects = ["postgres"]
behaviours = ["undefined-is-null"]

[[value]]
kind = "int64"
reads = "string"
reference = "pg-types 2.2, lib/textParsers.js: register(20, parseBigInteger), which returns the text"
docs = "https://github.com/brianc/node-pg-types/blob/v2.2.0/lib/textParsers.js#L113"
versions = "pg-types 2.x"
reasoning = "node-postgres returns int8 as a string so no value above 2^53 loses digits."
```

`typescript.rs` and `go.rs` become one generic lookup: the driver's `[[value]]` for the
column's kind, else `unknown`. ESLint `targets` stay user configuration.

### Behaviours

The closed list `compile.rs` accepts, each implemented once in the engine and cited by the
drivers that need it: `reject-mixed-percent`, `percent-lone-value` (rustmy),
`untyped-parameters` (asyncpg), `psycopg-sql-compose`, `tstring-format-specs`,
`double-colon-escape` (sqlx `Named`), `lowercase-field-names` (sqlx), `snake-field-names`
(scany), `field-mappers` (sqlx `Mapper` turns checks off), `undefined-is-null` (pg),
`named-args-rewrite` (pgx `NamedArgs`). A new behaviour adds a variant and its code, as an
inference rule's `@` result kind does.

## Gates

- `build.rs` fails on a missing `reference`, `docs`, `versions` or `reasoning`, an unknown
  key or behaviour, or a receiver two drivers claim (`r[hosts.drivers.reference]`).
- `test_every_driver_entry_is_asserted` fails for a call or value no mdtest or Go test data
  names with `driver:` (`r[hosts.drivers.coverage]`), like `test_every_inference_rule_is_asserted`.
- `scripts/check_driver_names.py` (prek hook) reads the packages, classes, methods and value
  types of the compiled files and fails when one appears as a string literal in
  `rust/crates/*/src`, `go/analyzer`, `npm/eslint-plugin` or `docs/assets/playground`
  outside tests and the driver files (`r[hosts.drivers.single-source]`).

## Hosts

| Host | Change |
|------|--------|
| CLI, `sqlty server`, `sqlty.core` | `sqlty-python` reads `sqlty_drivers::python()` in place of its constants |
| WebAssembly (playground, VS Code web, ESLint) | `drivers` operation; `typescript.rs`/`go.rs` tables replaced by lookups; `core.js` driver enum from the answer |
| `sqlty-vet` | one `drivers` FFI call per process; generic matcher replaces `takesQuery` and friends |

Parity (`r[hosts.parity]`) holds because every host reads one compiled table.

## Stages

Each stage is one PR, output identical on `tests/`, `go/analyzer/testdata` and the
real-world corpus, A/B measured.

1. Crate, format, compiler, gates; Python value tables (`driver_types`, `ASYNCPG_NOT_TEXT`)
   and accepted `driver` values.
2. Python call recognition (`drivers.rs` constants, `row_types.rs` helper list, messages).
3. Go: `drivers` FFI operation, generic matcher; closes D3.
4. TypeScript and Go value tables in `sqlty-wasm`.
5. The open driver gaps land as new driver files: gorp (gap 16), `Preparex`/`In` (gap 15),
   Prisma and Slonik (gap 19).

## Budget

The tables are static data; lookup is a `match` on the method name and then on the receiver
class, as today, so per-call cost does not change. `may_hold` becomes one `memchr::memmem`
pass for the package names the files declare (today 7 `contains` calls), so a module with no
driver costs at most what it does now. Go reads the table once per process (one FFI call)
instead of per call. Measured with `make bench-ab` (per-query CPU, `python_us_per_file`,
x1/x4) and the `sqlty-vet` benchmark; any regression beyond noise rejects the stage.

## Out of scope

- User-declared drivers in `sqlty.toml`: `[[functions]]` keeps naming the project's own
  helpers (open question 4).
- New drivers before stage 5, and ESLint tag defaults per driver.
- The runtime helpers `sqlty.drivers.*` (`r[hosts.python.drivers.helpers]`): they are the
  surface users import, not facts about a driver.

## Risks

- A format too general to read. Mitigation: only keys the current code needs; a fact the
  table cannot say is a behaviour.
- Python receiver resolution (`class_of`, aliases, `NewType`) is logic, not data; it stays
  in `drivers.rs`, now driven by the table.
- Moving Go matching behind FFI could slow `go vet`. Mitigation: one call per process,
  measured in stage 3.

## Open questions

1. Where the facts live.
   - a (recommended) TOML per driver, compiled by `build.rs`, a generated
     `docs/reference/drivers.md` table: same shape as `rules/**/*.inference.toml`.
   - b Markdown page per driver with front matter, like the rule pages
     (`docs/reference/rules/*.md`): one source for docs and data, but value tables of 30
     rows in YAML front matter are hard to read.
   - c One Rust module of `const` tables, no compiler: least work, no reference or coverage
     gate.
2. What the first stages cover.
   - a (recommended) Calls, parameters, row forms and value types, staged as above.
   - b Calls and parameters only; value tables stay in `typescript.rs`, `go.rs`,
     `config.rs`.
3. How Go and TypeScript get the tables.
   - a (recommended) The engine answers them once per process (`drivers` operation).
   - b The engine is asked per call: no host matching code at all, one FFI call per Go call
     expression.
   - c `build.rs` also writes Go and JavaScript source from the files: no FFI call, but
     generated host code in two more languages.
4. Users declaring their own drivers.
   - a (recommended) Not now; `[[functions]]` stays.
   - b Accept `[[drivers]]` in `sqlty.toml` in the same format (sqlvet's
     `sqlfunc_matchers`, CodeQL's user models), later replacing `[[functions]]`.
