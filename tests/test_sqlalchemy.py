from __future__ import annotations

from collections.abc import Iterator

import pytest
import sqlalchemy
from sqlalchemy import Connection, TextClause, create_engine
from sqlalchemy.orm import Session

from sqlty import SQL
from sqlty.drivers.sqlalchemy import text

QUERY = SQL[tuple[int, str]]("--sql\nSELECT id, name FROM users WHERE id > :id ORDER BY id")


@pytest.fixture
def conn() -> Iterator[Connection]:
    with create_engine("sqlite://").connect() as conn:
        conn.execute(sqlalchemy.text("CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT)"))
        conn.execute(sqlalchemy.text("INSERT INTO users VALUES (1, 'ada'), (2, 'bob')"))
        yield conn


def test_text_returns_the_sqlalchemy_clause() -> None:
    clause = text(QUERY)
    assert type(clause) is TextClause
    assert str(clause) == QUERY


def test_text_rows_run_on_sqlite(conn: Connection) -> None:
    assert conn.execute(text(QUERY), {"id": 1}).all() == [(2, "bob")]
    assert conn.execute(text(QUERY).bindparams(id=0)).all() == [(1, "ada"), (2, "bob")]
    assert conn.scalar(text(QUERY), {"id": 1}) == 2
    with Session(conn) as session:
        assert session.scalars(text(QUERY), {"id": 0}).all() == [1, 2]
