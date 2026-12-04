from __future__ import annotations

import os
import tomllib
from pathlib import Path

import pytest

from sqlty import _core

FIXTURE = Path(__file__).parent / "fixtures" / "pg_operators.toml"
CASES = tomllib.loads(FIXTURE.read_text())


def _rejected(query: str) -> list[str]:
    found = _core.check_queries(query, dialect="postgres")
    return [diag["message"] for diag in found if diag["rule"] == "rejected-query"]


def test_only_queries_postgres_rejects_are_reported() -> None:
    reported = {query: _rejected(query) for query in CASES}
    accepted = [
        f"{query}: {messages}"
        for query, messages in reported.items()
        if messages and CASES[query] == "ok"
    ]
    assert accepted == []
    assert sum(bool(messages) for messages in reported.values()) > len(CASES) // 3


@pytest.mark.pg
@pytest.mark.skipif(not os.environ.get("SQLTY_PG_DSN"), reason="SQLTY_PG_DSN not set")
def test_fixture_is_current() -> None:
    psycopg = pytest.importorskip("psycopg")
    from scripts.refresh_pg_operators import prepared, queries

    assert list(CASES) == queries(), "run scripts/refresh_pg_operators.py"
    with psycopg.connect(os.environ["SQLTY_PG_DSN"], autocommit=True) as conn:
        stale = [query for query in CASES if prepared(conn, query) != CASES[query]]
    assert stale == [], "run scripts/refresh_pg_operators.py"
