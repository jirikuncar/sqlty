"""The shape of the query bindings; the query cases themselves are mdtests."""

import pytest

from sqlty import _core

SCHEMA = "CREATE TABLE f (i INT, tx TEXT, arr INT[]); CREATE TABLE g (a INT NOT NULL);"


@pytest.mark.parametrize(
    "sql",
    ["SELECT $1 || arr FROM f", "INSERT INTO g VALUES ($1), ($2, $3)", "VALUES ($1)"],
)
def test_analyze_query_is_select_and_params(sql: str) -> None:
    columns = _core.analyze_select(sql, dialect="postgres", schema_sql=SCHEMA)
    params = _core.analyze_params(sql, dialect="postgres", schema_sql=SCHEMA)
    assert params is not None
    assert _core.analyze_query(sql, dialect="postgres", schema_sql=SCHEMA) == (columns, params)


def test_a_parenthesized_query_is_explained() -> None:
    found = _core.explain_select("(SELECT count(*) FROM g)", dialect="postgres", schema_sql=SCHEMA)
    assert found is not None
    assert [
        (name, type_rule[0], nullability_rule[0]) for name, type_rule, nullability_rule in found
    ] == [("count", "common.aggregate.count", "common.aggregate.count")]
