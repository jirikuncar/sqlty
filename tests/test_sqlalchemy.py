from __future__ import annotations

from collections.abc import Iterator
from typing import Any

import pytest
from sqlalchemy import Connection, create_engine, text
from sqlalchemy.orm import Session
from sqlty.drivers.sqlalchemy import execute, scalar

from sqlty import SQL
from tests._rows import Named, UserDC, UserNT, UserTD

QUERY = "--sql\nSELECT id, name FROM users WHERE id > :id AND id < 4 ORDER BY id"
NAME = "--sql\nSELECT name FROM users WHERE id = :id"


@pytest.fixture
def conn() -> Iterator[Connection]:
    with create_engine("sqlite://").connect() as conn:
        conn.execute(text("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT)"))
        conn.execute(text("INSERT INTO users VALUES (1, 'ada'), (2, 'bob'), (3, 'cy'), (4, NULL)"))
        yield conn


@pytest.mark.parametrize(
    ("form", "rows"),
    [
        (tuple[int, str], [(2, "bob"), (3, "cy")]),
        (UserNT, [UserNT(2, "bob"), UserNT(3, "cy")]),
        (UserTD, [{"id": 2, "name": "bob"}, {"id": 3, "name": "cy"}]),
        (UserDC, [UserDC(2, "bob"), UserDC(3, "cy")]),
        (UserTD | dict[str, Any], [{"id": 2, "name": "bob"}, {"id": 3, "name": "cy"}]),
        (tuple[int, str] | tuple[int], [(2, "bob"), (3, "cy")]),
    ],
)
def test_execute_builds_rows(conn: Connection, form: Any, rows: list[Any]) -> None:
    assert execute(conn, SQL[form](QUERY), {"id": 1}) == rows


def test_execute_protocol_rows_have_attributes(conn: Connection) -> None:
    rows = execute(conn, SQL[Named](QUERY), {"id": 1})
    assert [(row.id, row.name) for row in rows] == [(2, "bob"), (3, "cy")]


def test_execute_without_a_runtime_row_type_yields_tuples(conn: Connection) -> None:
    assert execute(conn, SQL(QUERY), params={"id": 2}) == [(3, "cy")]


def test_execute_on_a_session(conn: Connection) -> None:
    with Session(conn) as session:
        assert execute(session, SQL[UserNT](QUERY), {"id": 2}) == [UserNT(3, "cy")]
        assert execute(session, SQL[UserNT](QUERY).bind({"id": 2})) == [UserNT(3, "cy")]


def test_bound_params_must_be_a_mapping(conn: Connection) -> None:
    with pytest.raises(TypeError, match="mapping"):
        execute(conn, SQL[UserNT](QUERY).bind((1,)))


def test_class_union_raises(conn: Connection) -> None:
    with pytest.raises(TypeError, match="row builder"):
        execute(conn, SQL[UserDC | UserNT](QUERY), {"id": 0})


def test_scalar(conn: Connection) -> None:
    assert scalar(conn, SQL[tuple[str | None]](NAME), {"id": 2}) == "bob"
    assert scalar(conn, SQL[tuple[str | None]](NAME), {"id": 4}) is None
    with pytest.raises(LookupError):
        scalar(conn, SQL[tuple[str | None]](NAME), {"id": 5})
    with pytest.raises(ValueError, match="unpack"):
        scalar(conn, SQL[tuple[int]]("--sql\nSELECT id, name FROM users WHERE id = 1"))
