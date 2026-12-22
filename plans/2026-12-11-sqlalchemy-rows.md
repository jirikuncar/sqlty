# Typed rows from SQLAlchemy `text()` queries

Requirements: `r[hosts.python.drivers.helpers]` (changed by V1),
`r[hosts.python.drivers.sqlalchemy]` (added), `r[hosts.python.marker.drivers]` (one phrase
changed by V2), `r[hosts.python.rewrite.generated]` (new mdtest case of V1). Read and still
true: `r[hosts.python.sql.generic]`, `r[hosts.python.sql.params]`,
`r[hosts.python.types.drivers]`, `r[hosts.drivers.files]`, `r[hosts.drivers.single-source]`,
`r[hosts.parity]`.

## Gap, reproduced on main 0efcd9e7

mypy 2.5.0, Pyright 1.1.414 and ty 1.5.0, SQLAlchemy 2.1.10:

- `conn.execute(text(q)).all()` of `SQL[tuple[int, str | None]]` reveals
  `Sequence[Row[*tuple[Any, ...]]]`.
- `SQL[User]` run by `text()` returns `Row`s, not `User`s, and `sqlty check` says nothing:
  the SQLAlchemy driver definition declares no `rows`.

## Variants

Both are prototyped and compared; one ships first.

### V1: helper module

`sqlty.drivers.sqlalchemy` with `execute(conn, query, params=None) -> list[R]` and
`scalar(conn, query, params=None)`: `conn` is a `Connection` or `Session`, the query runs as
`text(query)`, and rows are built by position, the column names read once per result.
Building from `Row._mapping` costs 8 to 10 times the native call for 1000 rows. `Bound` from
`SQL.bind` works as for the other helpers. `scalar` takes only `SQL[tuple[T]]`.

### V2: typed `text()`

`sqlty.drivers.sqlalchemy.text(query: SQL[tuple[*Ts]])` returns `sqlalchemy.text(query)`
unchanged, declared for type checkers as a `TextClause`-like
`TypedReturnsRows[*Ts]` with `bindparams`. The user changes one import and keeps the
`Result` API, sync and async. Only tuple row types are accepted. It relies on
`sqlalchemy.sql.selectable.TypedReturnsRows` (not exported at the top level) and on
SQLAlchemy 2.1's `TypeVarTuple` signature: on 2.0 the columns are not typed.

## Hosts

Python only. A driver is one definition,
`rust/crates/sqlty-drivers/drivers/python/sqlalchemy.driver.toml`, compiled into the engine
that the CLI, server, playground and VS Code share; no Rust source changes are expected.

- V1 adds `[[calls]]` entries with `functions`, `query = 1` and `builds-rows` or
  `reads = "scalar"`, each asserted in `tests/mdtest/check/driver_entries.md`.
- V2 adds `sqlty.drivers.sqlalchemy.text` to the `wraps` of the `execute-text` entry.

Reading `scalar`, `scalars`, `stream` and `stream_scalars` with `text()` is a fix of its own
(`r[hosts.python.marker.drivers]`), which V2 depends on.

Dependencies: extra and dependency group `sqlalchemy`; CI's `--all-groups` installs it for
pytest and the type checker test.

## Docs

- `docs/guide/execute-raw-sql.md`: driver table and the SQLAlchemy section.
- `docs/reference/python-api.md`: `sqlty.drivers.sqlalchemy`.
- `docs/vs-sqlalchemy.md`: drop the "Typed `text()` results" gap. `docs/vs-asyncpg-typed.md`
  and `docs/vs-django.md`: say why `conn.fetch` and `raw()` are not gaps.
- `docs/reference/drivers.md` by its generator.

## Budget

A definition entry: no new pass and no change in scaling, measured with `make bench-ab`
against main. Run time: V2 costs nothing per query; V1 at most 2 times the native call for
1000 `NamedTuple` rows and 1.5 times for one row.

## Out of scope

- `tuple-rows` for a class row type run by `text()` (question 2).
- Checking Django `raw()` columns against model fields: needs reading models.

## Open questions

1. V2 on SQLAlchemy 2.0: the 2.1 signature and an extra of `sqlalchemy>=2.1` (recommended),
   a second function with the 2.0 signature, or V1 only for 2.0?
2. A class row type run by `text()`: report `tuple-rows`, accept only `NamedTuple`
   (recommended), or report nothing as today?
3. If V1 is built: async helpers (`execute_async`, as `sqlty.drivers.rustmy`) now or on
   request?
