# Typed rows from SQLAlchemy `text()` queries

Requirements: `r[hosts.python.drivers.helpers]` (changed), `r[hosts.python.drivers.sqlalchemy]`
(added), `r[hosts.python.rewrite.generated]` (new case in its mdtest). Read and still true:
`r[hosts.python.marker.drivers]`, `r[hosts.python.sql.generic]`, `r[hosts.python.sql.params]`,
`r[hosts.python.types.drivers]`, `r[hosts.parity]`.

## Gap, verified on main 67845c1

Revealed types with mypy 2.x, Pyright 1.1.4xx and ty 1.4, SQLAlchemy 2.1.10, asyncpg 0.32,
Django 6.1 + django-stubs, for `q = SQL[tuple[int, str]](...)`:

| Call | Revealed | Gap |
|------|----------|-----|
| `conn.execute(text(q)).all()` | `Sequence[Row[*tuple[Any, ...]]]` | Yes |
| `await conn.fetch(q)` (asyncpg) | `Any` / `list[Unknown]` | No: asyncpg rejects a `str` subclass at runtime (`TypeError: Expected str, got SQL`, documented in `execute-raw-sql.md`); `sqlty.drivers.asyncpg` types rows |
| `User.objects.raw(q)` (Django) | `RawQuerySet[User]` | No: rows are model instances, typed by django-stubs |

## Design

`sqlty.drivers.sqlalchemy` with `execute(conn, query, params=None) -> list[R]` and
`scalar(conn, query, params=None)`, like `sqlty.drivers.psycopg`: `conn` is a `Connection` or
`Session`, the query runs as `text(query)`, rows are built from `Row._mapping` by the same
builder as the asyncpg helpers (moved to `sqlty.drivers._forms`). `Bound` from `SQL.bind`
works as for the other helpers.

Rejected: a typed `text(q: SQL[tuple[*Ts]]) -> TypedReturnsRows[*Ts]`. It keeps SQLAlchemy's
`Result` API and all three checkers agree on it, but it types only tuple rows, relies on
`sqlalchemy.sql.selectable.TypedReturnsRows` (not exported at the top level) and on 2.1's
`TypeVarTuple` signature (2.0 uses `Generic[_TP]`).

## Hosts

Python only. `sqlty check` reads the helper calls through `BUNDLED` in
`sqlty-python/src/drivers.rs` (driver `sqlalchemy`, `:name` placeholders) and `row-style`
through `ROW_HELPERS` in `row_types.rs`. CLI, server, playground and VS Code share that code.
Go and TypeScript are unaffected.

## Budget

One more prefix in `BUNDLED`/`ROW_HELPERS` per call name already resolved: no new pass, no
change in scaling. Measured with `make bench-ab` against main.

## Out of scope

- `tuple-rows` for `conn.execute(text(q))` with a class row type.
- Async (`AsyncConnection`, `AsyncSession`): open question below.
- Checking Django `raw()` columns against model fields (needs reading models; gap #4).

## Open questions

1. Helper module (above) or typed `text()`?
2. Async helpers now (`execute_async`, `scalar_async`, as `sqlty.drivers.rustmy`) or later?
