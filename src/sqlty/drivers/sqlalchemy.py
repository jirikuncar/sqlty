"""Typed SQLAlchemy helpers driven by the row type of ``SQL[T]``.

The query runs as ``text(query)``, so its parameters are a mapping for its ``:name``
placeholders.
"""

import sys
from collections.abc import Callable, Iterable, Mapping
from typing import Final, cast, get_origin, overload

if sys.version_info >= (3, 15):
    from typing import TypeForm
else:
    from typing_extensions import TypeForm

from sqlalchemy import Connection, Result, text
from sqlalchemy.orm import Session

from sqlty import SQL, Bound, row_form
from sqlty.drivers._forms import only_value, uniform
from sqlty.drivers.asyncpg import row_builder

__all__ = ["execute", "scalar"]

type _Build[T] = Callable[[Iterable[object]], T]


def _builder[T](form: TypeForm[T], keys: tuple[str, ...]) -> _Build[T]:
    form = cast(TypeForm[T], uniform(form))
    if (get_origin(form) or form) is tuple:
        return cast(_Build[T], tuple)
    make = getattr(form, "_make", None)
    if isinstance(form, type) and issubclass(form, tuple) and make is not None:
        return cast(_Build[T], make)
    build = row_builder(form)
    return lambda row: build(dict(zip(keys, row, strict=True)))


def _run[T](
    conn: Connection | Session, query: SQL[T] | Bound[T], params: object
) -> tuple[SQL[T], Result[tuple[object, ...]]]:
    if isinstance(query, Bound):
        query, params = query
    if params is not None and not isinstance(params, Mapping):
        raise TypeError(f"SQLAlchemy takes a mapping of parameters, not {type(params).__name__}")
    return query, conn.execute(text(query), cast("Mapping[str, object] | None", params))


def _execute[T](
    conn: Connection | Session, query: SQL[T] | Bound[T], params: object = None
) -> list[T]:
    sql, result = _run(conn, query, params)
    build = _builder(cast(TypeForm[T], row_form(sql, tuple)), tuple(result.keys()))
    return list(map(build, result))


MYPY: Final = False

if MYPY:
    execute = _execute

else:

    @overload
    def execute[T](
        conn: Connection | Session, query: SQL[T, tuple[()]] | Bound[T], params: None = None
    ) -> list[T]: ...

    @overload
    def execute[T, P](conn: Connection | Session, query: SQL[T, P], params: P) -> list[T]: ...

    def execute(
        conn: Connection | Session, query: SQL[object] | Bound[object], params: object = None
    ) -> list[object]:
        """Return every row of ``query`` as ``T``, built by position.

        A query without a runtime row type (see ``sqlty.row_form``) gives tuples.
        Pyright and ty check ``params`` against ``SQL[T, P]``; mypy checks only ``SQL.bind``.

        Example:
            >>> users = execute(conn, SQL[User]("--sql\\n... WHERE id = :id"), {"id": 1})  # doctest: +SKIP
        """
        return _execute(conn, query, params)


def scalar[T](
    conn: Connection | Session, query: SQL[tuple[T]] | Bound[tuple[T]], params: object = None
) -> T:
    """Return the value of a one-column query's first row.

    Raises ``LookupError`` without a row and ``ValueError`` for a wider one.

    Example:
        >>> name = scalar(conn, SQL[tuple[str]]("--sql\\nSELECT name FROM users WHERE id = :id"), {"id": 1})  # doctest: +SKIP
    """
    _, result = _run(conn, query, params)
    return cast(T, only_value(result.first()))
