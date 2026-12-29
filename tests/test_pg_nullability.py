from __future__ import annotations

import os
import tomllib
from pathlib import Path

import pytest

from sqlty import core
from tests.test_pg_describe import compare

ROOT = Path(__file__).parent
FIXTURE = tomllib.loads((ROOT / "fixtures" / "pg_nullability.toml").read_text())
SCHEMA = FIXTURE["schema"] + "CREATE TABLE sink (v TEXT NOT NULL);"
ORIGINS = {
    (False, False): "never",
    (False, True): "parameter",
    (True, False): "query",
    (True, True): "query",
}
CASES = [
    pytest.param(case["origin"], case["type"], case["query"], id=case["query"])
    for rule in FIXTURE["rules"]
    for case in rule["cases"]
]


def test_every_rule_has_a_case() -> None:
    spec = (ROOT.parent / "spec" / "sql.md").read_text()
    table = spec.split("| Expression | Origin |\n", 1)[1].split("\n\n", 1)[0]
    rows = [row.split(" | ")[0].removeprefix("| ") for row in table.splitlines()[1:]]
    assert [rule["rule"] for rule in FIXTURE["rules"]] == [*rows, "relations"]
    assert all(rule["cases"] for rule in FIXTURE["rules"])


@pytest.mark.parametrize(("origin", "server_type", "query"), CASES)
def test_follows_the_rule(origin: str, server_type: str, query: str) -> None:
    columns = core.analyze_select(query, dialect="postgres", schema_sql=SCHEMA)
    assert columns is not None
    [column] = columns
    assert column.python_type is not None
    if origin != "parameter":
        assert column.python_type.endswith(" | None") == (origin == "query"), column
    assert compare(column, "v", server_type, "b") is None
    written = f"--sql\nINSERT INTO sink (v) SELECT q.v::text FROM ({query}) q"
    settings = core.Settings(dialect="postgres", schema_sql=SCHEMA)
    found = core.check_source(f"query = {written!r}\n", settings)
    assert [d["rule"] for d in found] == ["nullable-write"] * (origin == "query")


@pytest.mark.pg
@pytest.mark.skipif(not os.environ.get("SQLTY_PG_DSN"), reason="SQLTY_PG_DSN not set")
def test_the_server_agrees() -> None:
    psycopg = pytest.importorskip("psycopg")
    from scripts.refresh_pg_types import type_names

    given = FIXTURE["arguments"]
    absent = {
        name: [None] * len(value) if isinstance(value, list) else None
        for name, value in given.items()
    }
    wrong: list[str] = []
    with psycopg.connect(os.environ["SQLTY_PG_DSN"]) as conn:
        conn.execute("CREATE SCHEMA nullability")
        conn.execute("SET LOCAL search_path = nullability")
        conn.execute(FIXTURE["schema"])
        typnames = type_names(conn)
        nulls: dict[str, list[bool]] = {case.values[2]: [False, False] for case in CASES}
        for rows in ("", FIXTURE["rows"]):
            conn.execute(rows)
            for case in CASES:
                origin, server_type, query = case.values
                for at, arguments in enumerate((given, absent)):
                    cursor = conn.execute(query, arguments if "%(" in query else None)
                    nulls[query][at] |= any(value is None for (value,) in cursor)
                    actual = typnames[cursor.description[0].type_code]
                    if actual != server_type:
                        wrong.append(f"{query}: type {server_type}, server says {actual}")
        conn.rollback()
    for case in CASES:
        origin, _, query = case.values
        actual = ORIGINS[tuple(nulls[query])]
        if actual != origin:
            wrong.append(f"{query}: {origin}, server says {actual}")
    assert not wrong, "\n".join(wrong)
