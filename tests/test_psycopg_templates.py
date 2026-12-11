from __future__ import annotations

import os
from typing import Any

import pytest

psycopg = pytest.importorskip("psycopg")

from sqlty import SQLTemplate, row_form  # noqa: E402
from sqlty.drivers.psycopg import execute, scalar  # noqa: E402
from tests._rows import UserTD  # noqa: E402


@pytest.fixture(scope="module")
def conn() -> Any:
    dsn = os.environ.get("SQLTY_PG_DSN")
    if not dsn:
        pytest.skip("SQLTY_PG_DSN not set")
    with psycopg.connect(dsn) as conn:
        yield conn


def test_row_form_template() -> None:
    user_id = 1
    query = SQLTemplate[UserTD](
        t"--sql\nSELECT id::INTEGER, name::TEXT FROM users WHERE id = {user_id}"
    )
    assert row_form(query) is UserTD
    assert query.template.values == (1,)


def test_execute_template(conn: Any) -> None:
    if tuple(int(part) for part in psycopg.__version__.split(".")[:2]) < (3, 3):
        pytest.skip("psycopg runs t-strings from 3.3")
    n = 41
    query = SQLTemplate[UserTD](t"--sql\nSELECT {n}::INTEGER + 1 AS id, 'ada'::TEXT AS name")
    assert execute(conn, query).fetchone() == {"id": 42, "name": "ada"}
    assert scalar(conn, SQLTemplate[tuple[int]](t"--sql\nSELECT {n}::INTEGER")) == 41
