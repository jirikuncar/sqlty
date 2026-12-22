"""Typed SQLAlchemy helpers driven by the row type of ``SQL[T]``.

The query runs as ``text(query)``, so its parameters are a mapping for its ``:name``
placeholders.
"""

import sys
from collections import namedtuple
from collections.abc import Callable, Iterable, Mapping
from typing import Final, cast, get_origin, is_typeddict, overload

if sys.version_info >= (3, 13):
    from typing import is_protocol
else:
    from typing_extensions import is_protocol
if sys.version_info >= (3, 15):
    from typing import TypeForm
else:
    from typing_extensions import TypeForm

from sqlalchemy import Connection, Result, text
from sqlalchemy.orm import Session

from sqlty import SQL, Bound, row_form
from sqlty.drivers._forms import uniform

__all__ = ["execute", "scalar"]

type _Build[T] = Callable[[Iterable[object]], T]


def _builder[T](form: TypeForm[T], keys: tuple[str, ...]) -> _Build[T]:
    form = cast(TypeForm[T], uniform(form))
    origin = get_origin(form) or form
    if origin is tuple:
        return cast(_Build[T], tuple)
    if origin is dict or is_typeddict(form):
        return lambda row: cast(T, dict(zip(keys, row, strict=True)))
    if not isinstance(form, type):
        raise TypeError(f"no SQLAlchemy row builder for {form!r}")
    if issubclass(form, tuple) and hasattr(form, "_make"):
        return cast(_Build[T], form._make)
    if issubclass(form, tuple):
        return lambda row: cast(Callable[..., T], form)(*row)
    if is_protocol(form):
        record = namedtuple("Row", keys, rename=True)  # noqa: PYI024
        return cast(_Build[T], record._make)
    return lambda row: form(**dict(zip(keys, row, strict=True)))


def _run[T](
    conn: Connection | Session, query: SQL[T] | Bound[T], params: object
) -> tuple[SQL[T], Result[tuple[object, ...]]]:
    if isinstance(query, Bound):
        query, params = query
    if params is not None and not isinstance(params, Mapping):
        raise TypeError(f"SQLAlchemy takes a mapping of parameters, not {type(params).__name__}")
    return query, conn.execute(text(query), cast("Mapping[str, object] | None", params))


MYPY: Final = False

if MYPY:

    def execute[T](
        conn: Connection | Session, query: SQL[T] | Bound[T], params: object = None
    ) -> list[T]:
        return _execute(conn, query, params)

else:

    @overload
    def execute[T](
        conn: Connection | Session, query: SQL[T, tuple[()]] | Bound[T], params: None = None
    ) -> list[T]: ...

    @overload
    def execute[T, P](conn: Connection | Session, query: SQL[T, P], params: P) -> list[T]: ...

    def execute[T](
        conn: Connection | Session, query: SQL[T] | Bound[T], params: object = None
    ) -> list[T]:
        """Run ``query`` and return its rows as ``T``.

        Queries without a runtime row type (see ``sqlty.row_form``) yield tuples.
        ``params`` are checked against the ``P`` of ``SQL[T, P]`` by pyright and ty; a
        ``Bound`` from ``SQL.bind`` carries its own, checked by every type checker.

        Example:
            >>> users = execute(conn, SQL[User]("--sql\\n... WHERE id = :id"), {"id": 1})  # doctest: +SKIP
        """
        return _execute(conn, query, params)


def _execute[T](conn: Connection | Session, query: SQL[T] | Bound[T], params: object) -> list[T]:
    sql, result = _run(conn, query, params)
    build = _builder(cast(TypeForm[T], row_form(sql, tuple)), tuple(result.keys()))
    return list(map(build, result))


def scalar[T](
    conn: Connection | Session, query: SQL[tuple[T]] | Bound[tuple[T]], params: object = None
) -> T:
    """Return the single column of the first row of ``query``.

    A query yielding no rows raises ``LookupError``, so ``None`` always means SQL ``NULL``,
    and a row of more than one column raises ``ValueError``.

    Example:
        >>> name = scalar(conn, SQL[tuple[str]]("--sql\\nSELECT name FROM users WHERE id = :id"), {"id": 1})  # doctest: +SKIP
    """
    _, result = _run(conn, query, params)
    row = result.first()
    if row is None:
        raise LookupError("query returned no rows")
    (value,) = row
    return cast(T, value)
