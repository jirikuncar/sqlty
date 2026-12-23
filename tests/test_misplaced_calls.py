from __future__ import annotations

import tomllib
from pathlib import Path

import pytest

from sqlty import _core

FIXTURE = Path(__file__).parent / "fixtures" / "misplaced_calls.toml"
FIXTURE_DATA = tomllib.loads(FIXTURE.read_text())
SCHEMA: str = FIXTURE_DATA["schema"]
CASES: dict[str, dict[str, str]] = FIXTURE_DATA["cases"]
MISPLACED = (
    "aggregate functions are not allowed",
    "aggregate function calls cannot",
    "window functions are not allowed",
    "requires an OVER clause",
    "misuse of aggregate",
    "misuse of window function",
    "must appear in the GROUP BY clause",
    'window "',
    "no such window",
    'column "',
)
KNOWN_GAPS: dict[tuple[str, str], str] = {
    (
        "postgres",
        "SELECT org_id FROM users GROUP BY org_id ORDER BY (SELECT o.id FROM orgs o WHERE o.name = users.name LIMIT 1)",
    ): "a subquery's outer columns are grouped, or not, by the outer query",
    **{
        (dialect, "SELECT count(*) AS n FROM users GROUP BY 1"): "a GROUP BY position is not read"
        for dialect in ("postgres", "sqlite")
    },
}


def _reported(query: str, dialect: str) -> list[str]:
    found = _core.check_queries(query, dialect=dialect, schema_sql=SCHEMA)
    return [
        diag["message"]
        for diag in found
        if diag["rule"] in {"rejected-query", "ungrouped-column", "unknown-column"}
    ]


@pytest.mark.parametrize("dialect", ["postgres", "sqlite"])
def test_reports_misplaced_calls_the_database_rejects(dialect: str) -> None:
    reported = {query: _reported(query, dialect) for query in CASES}
    accepted = [
        f"{query}: {messages}"
        for query, messages in reported.items()
        if messages and CASES[query][dialect] == "ok"
    ]
    missed = [
        query
        for query, messages in reported.items()
        if not messages
        and CASES[query][dialect].startswith(MISPLACED)
        and (dialect, query) not in KNOWN_GAPS
    ]
    fixed = [
        query for (gap_dialect, query) in KNOWN_GAPS if gap_dialect == dialect and reported[query]
    ]
    assert (accepted, missed, fixed) == ([], [], [])
