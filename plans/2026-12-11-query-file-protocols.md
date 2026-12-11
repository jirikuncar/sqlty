# Typed functions for queries in `.sql` files

Requirements: `r[hosts.python.queries-files.protocol]`,
`r[hosts.python.queries-files.protocol-returns]`, `r[hosts.python.rewrite.queries-protocol]`.
Builds on `r[hosts.python.queries-files]`, `r[hosts.python.sql.row-check]`,
`r[hosts.python.sql.params]`, `r[hosts.python.rewrite.generated]`. Reopens the stubs item
of issue 945 (dropped for want of a plan).

## Problem

aiosql 16 requires a header to list its parameters (`get-user(id)^`), except for `#`, `*!`
and `<!`, unless `mandatory_parameters=False`. On main 67845c1, `aiosql.from_path("sql/users.sql", "sqlite3").get_user_by_email(conn,
emial=...)` is `Any` to mypy 2.4.1 and `Unknown` to ty 1.4.0: a misspelled argument, a
wrong row use or a missing query all pass. `sqlty check -v` already infers each query's
parameters and row type but prints them only.

## Design

No generated file and no runtime code. The types live in a `Protocol` in Python source,
attached by `typing.cast(UsersQueries, aiosql.from_path(...))`, as `SQL[R]` attaches a row
type to a string:

- `rewrite` / `check --fix` write it (generated class, like `row-style` classes) and wrap
  the call in the `cast`; `strip` removes both.
- `check` compares the class with the file: methods, parameter names, return shape
  (`stale-query-protocol`), parameter types (`params-type-mismatch`) and row types (the
  Row type rules, so a hand-written `NamedTuple` or `TypedDict` row is checked as `SQL[R]`
  is).
- Type checkers then check every call; sqlty does not check call sites itself.

Alternatives considered:

| Option | For | Against |
|--------|-----|---------|
| `cast` + `Protocol` in source (this plan) | No new command or file kind; same rewrite/check loop as `SQL[R]`; hand-written rows allowed | A `cast` at each loader call |
| Generated `.pyi`/module per query file (`sqlty generate`, sqlc style) | No edit to the user's code | New command and file kind to keep in step; still needs a `cast` to reach the type; the stubs item already in `plans/2026-02-13-future.md` |
| `SQL[R, P].file(path, name)` typed loader (#20) | No aiosql needed | Does not type aiosql users' calls; runtime file I/O in `sqlty` |

## Engine

All logic in `sqlty-python` (Rust), so the CLI, `sqlty server` and `sqlty.core` agree:

1. Module facts gain the `aiosql.from_path` calls with literal arguments (one pass, already
   walked for driver calls) and the `cast` target.
2. The workspace hands the named queries of the matching `queries` file (already split and
   analyzed for `check`) to the Python check; the engine does no I/O.
3. The protocol check resolves the class (`r[hosts.python.types.static]`), matches methods
   by name in one map lookup each, and reuses the params and row comparisons.
4. `rewrite` renders the class from the same signatures `check -v` prints.

The playground and ESLint have no query files: nothing to report there
(`r[hosts.parity]` difference named in the requirement).

## Budget

The work is per `from_path` call: one map lookup per method plus the existing row and
params comparisons, on queries `check` already analyzes. Files without `aiosql` skip it
(gate on the import, as driver calls do). Measured with `make bench-ab` on the synthetic
project plus a variant with N query files and N protocols doubled 1x to 32x
(instructions, CPU, RSS).

## Rule

`stale-query-protocol`: a new page in `docs/reference/rules/` (group `rewrite`, error,
fixable), added with the code.

## Out of scope

PugSQL (`pugsql.module(dir)`, dict rows), `from_path` of a directory (nested `Queries`),
`from_str`, extra `from_path` arguments (`kwargs_only`, `record_classes`, `kwargs`),
`record_class` and `:obj.attr` queries beyond the method's presence, the `duckdb`, `asyncpg`,
`pg8000` and MySQL adapters, sqlc and PgTyped (their own generators type them).

## Risks

- Rows follow the driver's default row factory. A `row_factory` set on the connection, or
  `kwargs={"cursor_as_dict": True}`, changes them where sqlty cannot see; the second is a
  `from_path` argument, so that call is not checked.
- aiosql's adapter return values are not part of a typed API; a cell of the returns table
  can change in a release. The table is verified against aiosql 16.2 in a test that runs
  aiosql (test dependency group), so a bump that breaks it fails CI.

## Open questions

1. Is the `cast` + `Protocol` design right, or a generated module or `SQL.file` (worked
   examples are in the maintainer's notes, outside the repository)?
2. Include PugSQL in the first cut?
