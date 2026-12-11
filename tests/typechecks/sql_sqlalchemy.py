"""The SQLAlchemy helpers type rows from SQL[T] and take a connection or session.

mypy: ok
pyright: ok
ty: ok
"""

from typing import NamedTuple, TypedDict, assert_type

from sqlalchemy import Connection
from sqlalchemy.orm import Session

from sqlty import SQL
from sqlty.drivers.sqlalchemy import execute, scalar


class User(NamedTuple):
    id: int
    name: str


class ById(TypedDict):
    id: int


def main(conn: Connection, session: Session) -> None:
    by_id = SQL[User, ById]("--sql\nSELECT id, name FROM users WHERE id = :id")
    assert_type(execute(conn, by_id, {"id": 1}), list[User])
    assert_type(execute(session, by_id.bind({"id": 1})), list[User])
    assert_type(execute(conn, SQL[tuple[int, str | None]]("--sql\nSELECT id, name FROM users")), list[tuple[int, str | None]])
    assert_type(scalar(session, SQL[tuple[str | None]]("--sql\nSELECT name FROM users")), str | None)
