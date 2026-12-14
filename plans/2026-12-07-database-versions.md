# Target database versions per database

> **Status:** stages 1 to 4 shipped in [#2000](https://github.com/jirikuncar/sqlty/pull/2000), [#2001](https://github.com/jirikuncar/sqlty/pull/2001), [#2002](https://github.com/jirikuncar/sqlty/pull/2002) and [#2003](https://github.com/jirikuncar/sqlty/pull/2003); stage 5 in [#2004](https://github.com/jirikuncar/sqlty/pull/2004); stage 6: the WebAssembly engine, the ESLint plugin and `sqlty-vet` in [#2005](https://github.com/jirikuncar/sqlty/pull/2005), `sqlty.core` in [#2006](https://github.com/jirikuncar/sqlty/pull/2006); more SQLite syntax gates (stage 3) in [#2007](https://github.com/jirikuncar/sqlty/pull/2007). Left, each waiting on a decision: DuckDB gates and `sqlty breaking`.

Tracks [#1848](https://github.com/jirikuncar/sqlty/issues/1848): a query valid only on a newer
server than the app supports is typed and nothing is reported.

## Stages

| Stage | What | Where |
|-------|------|-------|
| 1 | `version` key (top level and per database, inherited); PostgreSQL syntax the oldest allowed version lacks is `unsupported-syntax` in `check`, for queries in Python and `.sql` files | `sqlty-config`, `analyzer/versions.rs`, `Databases::versions`, `sqlty-project` |
| 2 | The version each function arrived in, per engine; a function missing from the oldest version is `unknown-function` with the same hint | function tables, `analyzer/functions.rs` |
| 3 | SQLite syntax (`RETURNING` 3.35, `->`/`->>` 3.38) and function gates; DuckDB left for later | `analyzer/versions.rs` |
| 4 | `RETURNING old`/`new` typed, and `unsupported-syntax` before PostgreSQL 18 | analyzer |
| 5 | Behavior that changed between allowed versions (a result type, a removed function) | analyzer |
| 6 | `sqlty breaking`, the ESLint plugin (`version` option), `sqlty-vet`, the WebAssembly engine and `sqlty.core` | hosts |

## Stage 1

- `version` is a specifier: clauses of `>=`, `>`, `<=`, `<`, `==` or `!=` and a version of
  dot-separated numbers, joined by commas. The oldest allowed version is the highest of the
  `>=`, `>` and `==` bounds; without one any version is allowed and nothing is reported.
- The versions ride on `Databases`, so a query a marker or `.sql` header routes to another
  database is checked with that database's versions; a project with `version` and no
  `databases` is routed like one with them.
- Gates: `MERGE` (15), `MERGE ... RETURNING`, `WHEN NOT MATCHED BY SOURCE`, `JSON_TABLE` (17),
  `IGNORE NULLS`/`RESPECT NULLS` (19). The columns stay typed.
- A database that sets another `dialect` inherits no top-level `version`.
- Gaps: `rewrite` still types such queries without a word.

## Stage 2

- `scripts/generate_function_catalog.py` marks each PostgreSQL function whose name
  `pg_proc.dat` of 14 lacks with the first release whose `pg_proc.dat` has it (15 to 17);
  `functions/compile.rs` reads it as `Signature::since`.
- A call, in an expression or `FROM`, of a built-in whose every overload is newer than the
  oldest allowed version is `unknown-function`, unless the schema defines a function of that
  name.
- Gaps: by name only, so a new overload of an older function (`random(min, max)`, 17) is not
  reported; a function older than 14 counts as always there.

## Stage 3

- SQLite: `RETURNING` (3.35) and `->`/`->>` (3.38) are `unsupported-syntax`; the core
  functions of the release notes since 3.32 (`iif`, math, `unixepoch`, `concat`, `jsonb_*`, ...)
  are `unknown-function` through `SQLITE_SINCE` of the generator, as `since` is now a dotted
  version.
- `UPDATE ... FROM` (3.33), `RIGHT`/`FULL JOIN` and `IS [NOT] DISTINCT FROM` (3.39) followed.
- Gaps: `MATERIALIZED` CTEs (3.35) do not parse in sqlparser's SQLite dialect; functions are gated by name, so `iif(B, V)` (3.48) is not
  reported on 3.32; the math functions also need `SQLITE_ENABLE_MATH_FUNCTIONS`, the
  percentile ones `SQLITE_ENABLE_PERCENTILE`, and before 3.38 the JSON functions
  `SQLITE_ENABLE_JSON1`, which no `version` can tell.
- DuckDB is left for later: its releases break syntax both ways, so a gate list needs its own
  research.

## Stage 4

- On PostgreSQL, `RETURNING` reads `old` and `new` as the target's rows: `old` is NULL for an
  `INSERT` (also `ON CONFLICT DO UPDATE`) and a `MERGE` that inserts, `new` for a `DELETE` and
  a `MERGE` that deletes. A target or `FROM`/`USING`/`MERGE` source named `old` or `new` hides it.
- `RETURNING old`/`new` the oldest allowed version lacks is `unsupported-syntax` (18).
- They are typed whatever the versions, as typing follows the newest allowed version and an
  upper bound below 18 is rare.
- Gaps: `RETURNING WITH (OLD AS o, NEW AS n)` does not parse in sqlparser; `new` keeps the
  table's declared nullability, not what `SET` and `WHERE` prove of the target; the whole
  row (`to_jsonb(old)`, `(old).name`) is neither typed nor version-checked; a subquery's own
  source named `old` in `RETURNING` is reported as the row version.

## Stage 5

- `pg_proc.dat` and the function tables of `func.sgml` of 14.0 to 17 show no documented
  function whose result type changed; the changed results are record shapes of the
  statistics and replication functions behind system views (`pg_get_replication_slots`), which
  sqlty does not type. The documented functions removed are the exclusive backup ones of 15:
  `pg_start_backup`, `pg_stop_backup`, `pg_is_in_backup`, `pg_backup_start_time`.
- `Versions` keeps its upper bound; a call of a removed built-in is `unknown-function`
  naming the version that removed it when an allowed version is at or after it, unless the
  schema defines a function of that name. The list is hand-written in `analyzer/versions.rs`.
- Gaps: a removed function stays untyped even when every allowed version has it
  (`">=14,<15"`), and keeps the plain `unknown-function` too; 18's removal of
  `pg_timezone_abbrevs()` (behind the view) and new or dropped overloads of a kept
  function (`json_strip_nulls(json, bool)`, 18) are not checked.

## Stage 6

- The WebAssembly engine reads `version` from a `sqlty.toml` and from the `settings` a host
  resolved; a file of a database that sets another `dialect` takes no top-level `version`
  (`project::file_table`), as in `sqlty check`. The `query` op reports the gaps of the
  database a marker names, so `sqlty-vet` (through `sqlty service`) reports them too.
- The ESLint plugin takes a `version` option, over the one of `sqlty.toml`.
- `sqlty.core.load_schema(..., version=">=16")`: `check_source` reports what the oldest
  allowed version lacks; each database of `databases` keeps the `version` it was loaded with.
- Still open: `sqlty breaking`. In the engine, a query whose
  marker names a database other than the file's is checked with the file's versions;
  `sqlty-vet` reads the whole project, so it routes them.
