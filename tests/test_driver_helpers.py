from __future__ import annotations

import asyncio
import re
from collections.abc import Callable
from typing import Any

import pytest

from sqlty import SQL
from sqlty.drivers import asyncpg as asyncpg_driver
from sqlty.drivers import psycopg as psycopg_driver
from sqlty.drivers import rustmy as rustmy_driver
from tests._rows import Named, UserDC, UserNT, UserTD
from tests.test_asyncpg import Executor
from tests.test_rustmy import _sync

QUERY = "--sql\nSELECT id::INTEGER, name::TEXT FROM users"
SCALAR = "--sql\nSELECT id::INTEGER FROM users"


def asyncpg_row(form: Any, values: tuple[Any, ...]) -> Any:
    return asyncpg_driver.row_builder(form)(dict(zip(("id", "name"), values, strict=True)))


def rustmy_row(form: Any, values: tuple[Any, ...]) -> Any:
    return rustmy_driver.execute(_sync([values]), SQL[form](QUERY)).fetchone()


def asyncpg_scalar(rows: list[tuple[Any, ...]]) -> Any:
    named = [dict(zip(("id", "name"), row, strict=False)) for row in rows]
    return asyncio.run(asyncpg_driver.fetchval(Executor(named), SQL[tuple[int | None]](SCALAR)))


def rustmy_scalar(rows: list[tuple[Any, ...]]) -> Any:
    return rustmy_driver.scalar(_sync(rows), SQL[tuple[int | None]](SCALAR))


ROW_DRIVERS = [asyncpg_row, rustmy_row]
SCALAR_DRIVERS = [asyncpg_scalar, rustmy_scalar]
REJECTING_DRIVERS: list[tuple[str, Callable[[Any], object]]] = [
    ("asyncpg", asyncpg_driver.row_builder),
    ("psycopg", psycopg_driver.row_factory),
    ("rustmy", lambda form: rustmy_driver.execute(_sync([]), SQL[form](QUERY))),
]


# fmt: off
@pytest.mark.parametrize("build", ROW_DRIVERS)
@pytest.mark.parametrize(("form", "expected"), [
    (tuple[int, str], (1, "ada")),
    (UserNT, UserNT(1, "ada")),
    (UserTD, {"id": 1, "name": "ada"}),
    (dict[str, Any], {"id": 1, "name": "ada"}),
    (UserDC, UserDC(1, "ada")),
])
# fmt: on
def test_a_row_is_built_as_its_row_type(build: Any, form: Any, expected: Any) -> None:
    built = build(form, (1, "ada"))

    assert built == expected
    assert type(built) is type(expected)


@pytest.mark.parametrize("build", ROW_DRIVERS)
def test_a_protocol_row_is_read_by_attribute(build: Any) -> None:
    row = build(Named, (1, "ada"))

    assert (row.id, row.name) == (1, "ada")


@pytest.mark.parametrize(("driver", "reject"), REJECTING_DRIVERS)
@pytest.mark.parametrize("form", [int | str, list[int]])
def test_a_row_type_no_row_can_be_built_as_is_rejected(
    driver: str, reject: Callable[[Any], object], form: Any
) -> None:
    with pytest.raises(TypeError, match=f"no {driver} row .* for {re.escape(str(form))}"):
        reject(form)


@pytest.mark.parametrize("scalar", SCALAR_DRIVERS)
def test_a_scalar_is_the_first_value_of_the_first_row(scalar: Any) -> None:
    assert scalar([(7,), (8,)]) == 7
    assert scalar([(None,)]) is None


@pytest.mark.parametrize("scalar", SCALAR_DRIVERS)
def test_a_scalar_needs_a_row_with_one_column(scalar: Any) -> None:
    with pytest.raises(LookupError, match="no rows"):
        scalar([])
    with pytest.raises(ValueError, match="too many values"):
        scalar([(1, "ada")])
