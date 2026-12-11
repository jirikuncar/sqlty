from __future__ import annotations

from collections.abc import Iterator
from typing import Any

import pytest

from sqlty import SQL
from tests._rows import Named, UserDC, UserNT, UserTD

sqlalchemy = pytest.importorskip("sqlalchemy")
from sqlalchemy.orm import Session  # noqa: E402
from sqlty.drivers.sqlalchemy import execute, scalar  # noqa: E402

QUERY = "--sql\nSELECT id, name FROM users WHERE id > :id ORDER BY id"


@pytest.fixture
def conn() -> Iterator[sqlalchemy.Connection]:
    engine = sqlalchemy.create_engine("sqlite://")
    with engine.connect() as conn:
        conn.execute(
            sqlalchemy.text("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL)")
        )
        conn.execute(sqlalchemy.text("INSERT INTO users VALUES (1, 'ada'), (2, 'bob')"))
        yield conn


@pytest.mark.parametrize(
    ("form", "first"),
    [
        (tuple[int, str], (1, "ada")),
        (UserNT, UserNT(1, "ada")),
        (UserTD, {"id": 1, "name": "ada"}),
        (UserDC, UserDC(1, "ada")),
        (UserTD | dict[str, Any], {"id": 1, "name": "ada"}),
    ],
)
def test_execute_builds_rows(conn: sqlalchemy.Connection, form: Any, first: Any) -> None:
    assert execute(conn, SQL[form](QUERY), {"id": 0})[0] == first


def test_execute_protocol_rows_have_attributes(conn: sqlalchemy.Connection) -> None:
    (row,) = execute(conn, SQL[Named](QUERY), {"id": 1})
    assert (row.id, row.name) == (2, "bob")


def test_execute_without_a_runtime_row_type_yields_tuples(conn: sqlalchemy.Connection) -> None:
    assert execute(conn, SQL(QUERY), {"id": 0}) == [(1, "ada"), (2, "bob")]


def test_execute_on_a_session_with_bound_params(conn: sqlalchemy.Connection) -> None:
    with Session(conn) as session:
        assert execute(session, SQL[UserNT](QUERY).bind({"id": 1})) == [UserNT(2, "bob")]


def test_class_union_raises(conn: sqlalchemy.Connection) -> None:
    with pytest.raises(TypeError, match="row builder"):
        execute(conn, SQL[UserDC | UserNT](QUERY), {"id": 0})


def test_scalar(conn: sqlalchemy.Connection) -> None:
    query = SQL[tuple[str]]("--sql\nSELECT name FROM users WHERE id = :id")
    assert scalar(conn, query, {"id": 2}) == "bob"
    with pytest.raises(LookupError):
        scalar(conn, query, {"id": 3})
