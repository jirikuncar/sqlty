"""Typed SQLAlchemy ``text()`` driven by the row type of ``SQL[tuple[...]]``.

The column types reach type checkers with SQLAlchemy 2.1.
"""

from typing import TYPE_CHECKING, Never, cast

import sqlalchemy

from sqlty import SQL

if TYPE_CHECKING:
    from typing import Self

    from sqlalchemy.sql.elements import ClauseElement
    from sqlalchemy.sql.selectable import TypedReturnsRows

    class TypedText[*Ts](TypedReturnsRows[*Ts]):
        def bindparams(self, *binds: ClauseElement, **names_to_values: object) -> Self: ...


__all__ = ["text"]


def text[*Ts](query: SQL[tuple[*Ts], Never]) -> "TypedText[*Ts]":
    """Return ``sqlalchemy.text(query)``, typed to return rows of ``query``'s columns.

    Example:
        >>> str(text(SQL[tuple[int]]("--sql\\nSELECT 1")))
        '--sql\\nSELECT 1'
    """
    return cast("TypedText[*Ts]", sqlalchemy.text(query))
