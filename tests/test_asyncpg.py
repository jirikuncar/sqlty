from __future__ import annotations

import asyncio
from typing import Any

import pytest

from sqlty import SQL
from sqlty.drivers.asyncpg import execute, fetch, fetchrow, row_builder
from tests._rows import UserDC, UserNT, UserTD

QUERY = "--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id > $1"
ROWS = [{"id": 1, "name": "ada"}, {"id": 2, "name": "bob"}]


class Executor:
    def __init__(self, rows: list[dict[str, Any]]) -> None:
        self.rows = rows
        self.calls: list[tuple[str, tuple[Any, ...], float | None]] = []

    async def fetch(self, query: str, *args: Any, timeout: float | None = None) -> list[Any]:
        assert type(query) is str
        self.calls.append((query, args, timeout))
        return self.rows

    async def fetchrow(self, query: str, *args: Any, timeout: float | None = None) -> Any:
        assert type(query) is str
        self.calls.append((query, args, timeout))
        return self.rows[0] if self.rows else None

    async def execute(self, query: str, *args: Any, timeout: float | None = None) -> str:
        assert type(query) is str
        self.calls.append((query, args, timeout))
        return f"DELETE {len(self.rows)}"


def test_fetch_builds_rows_and_passes_args() -> None:
    conn = Executor(ROWS)
    rows = asyncio.run(fetch(conn, SQL[UserDC](QUERY), 0, timeout=2.0))
    assert rows == [UserDC(1, "ada"), UserDC(2, "bob")]
    assert conn.calls == [(QUERY, (0,), 2.0)]


def test_fetch_without_a_runtime_row_type_yields_tuples() -> None:
    assert asyncio.run(fetch(Executor(ROWS), SQL(QUERY), 0)) == [(1, "ada"), (2, "bob")]


def test_bound_params_come_before_args() -> None:
    conn = Executor(ROWS)
    query = SQL[UserTD](
        "--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id > $1 AND name <> $2"
    )
    assert asyncio.run(fetch(conn, query.bind((0,)), "x")) == ROWS
    assert conn.calls == [(query, (0, "x"), None)]


@pytest.mark.parametrize("params", [{"id": 0}, None])
def test_bound_params_must_be_positional(params: Any) -> None:
    query = SQL[UserTD](QUERY)
    with pytest.raises(TypeError, match="positional parameters"):
        asyncio.run(fetch(Executor(ROWS), query.bind(params)))


@pytest.mark.parametrize(
    ("form", "expected"),
    [(tuple[int, str] | tuple[str], (1, "ada")), (UserTD | dict[str, Any], ROWS[0])],
)
def test_row_builder_union(form: Any, expected: Any) -> None:
    assert row_builder(form)(ROWS[0]) == expected


def test_row_builder_class_union() -> None:
    with pytest.raises(TypeError, match="no asyncpg row builder"):
        row_builder(UserDC | UserNT)


def test_fetchrow() -> None:
    assert asyncio.run(fetchrow(Executor(ROWS), SQL[UserNT](QUERY), 0)) == UserNT(1, "ada")
    assert asyncio.run(fetchrow(Executor([]), SQL[UserNT](QUERY), 0)) is None


def test_execute() -> None:
    conn = Executor(ROWS)
    assert (
        asyncio.run(execute(conn, SQL("--sql\nDELETE FROM users WHERE id > $1"), 0)) == "DELETE 2"
    )
