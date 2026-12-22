"""SQLTy's text() types the rows of a SQLAlchemy textual query from SQL[tuple[...]].

mypy: ok
pyright: ok
ty: ok
"""

from collections.abc import Sequence
from typing import TypedDict, assert_type

from sqlalchemy import Connection, Row
from sqlalchemy.ext.asyncio import AsyncConnection, AsyncSession
from sqlalchemy.orm import Session

from sqlty import SQL
from sqlty.drivers.sqlalchemy import text

QUERY = SQL[tuple[int, str | None]]("--sql\nSELECT id, name FROM users WHERE id = :id")
COUNT = SQL[tuple[int]]("--sql\nSELECT count(*) FROM users")


class ById(TypedDict):
    id: int


BY_ID = SQL[tuple[int], ById]("--sql\nSELECT id FROM users WHERE id = :id")


def main(conn: Connection, session: Session) -> None:
    assert_type(conn.execute(text(QUERY), {"id": 1}).all(), Sequence[Row[int, str | None]])
    assert_type(conn.execute(text(QUERY)).one()[1], str | None)
    for _, name in conn.execute(text(QUERY)):
        assert_type(name, str | None)
    assert_type(session.scalars(text(COUNT)).all(), Sequence[int])
    assert_type(conn.scalar(text(COUNT)), int | None)
    assert_type(conn.execute(text(QUERY).bindparams(id=1)).one()[0], int)
    assert_type(conn.execute(text(BY_ID), {"id": 1}).one()[0], int)


async def main_async(conn: AsyncConnection, session: AsyncSession) -> None:
    assert_type((await conn.execute(text(QUERY))).one()[1], str | None)
    assert_type((await session.execute(text(QUERY))).one()[1], str | None)
    assert_type(await session.scalar(text(COUNT)), int | None)
