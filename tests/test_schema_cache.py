import pytest

from sqlty import core


def _schema(i: int) -> str:
    return f"CREATE TABLE t (c{i} INTEGER NOT NULL);"


def test_alternating_and_many_schemas_stay_distinct() -> None:
    for i in [*range(20), *reversed(range(20)), 3, 3, 17, 0]:
        assert core.analyze_select("SELECT * FROM t", schema_sql=_schema(i)) == [
            (f"c{i}", "int", "INT")
        ]


def test_dialect_is_part_of_the_key() -> None:
    sql = "CREATE TABLE t (a INT3 ZEROFILL);"
    assert core.analyze_select("SELECT a FROM t", dialect="mysql", schema_sql=sql) != (
        core.analyze_select("SELECT a FROM t", dialect="postgres", schema_sql=sql)
    )


def test_source_without_queries_is_unchanged_by_schema() -> None:
    source = "def f():\n    return 1\n"
    schema = _schema(0)
    assert core.check_source(source, core.Settings(schema_sql=schema)) == core.check_source(source)
    assert core.rewrite_source(source, core.Settings(schema_sql=schema)) == source
    assert core.fix_source(source, core.Settings(schema_sql=schema)) == source


def test_source_with_a_query_uses_the_schema() -> None:
    source = 'q = "--sql\\nSELECT * FROM t"\n'
    assert "SQL[tuple[int]]" in core.rewrite_source(source, core.Settings(schema_sql=_schema(0)))


def test_sources_skipped_for_lack_of_sql_have_no_schema_diagnostics() -> None:
    style = {"import_style": "from sqlty import SQL as Q"}
    source = 'q = Q[tuple[str]]("SELECT c0 FROM t")\n'
    assert core.check_source(source, core.Settings(schema_sql=_schema(0), **style)) == (
        core.check_source(source, core.Settings(**style))
    )


def test_a_loaded_schema_stands_in_for_its_text() -> None:
    sql = "CREATE TABLE t (a INT3 ZEROFILL NOT NULL); CREATE TABLE bad (x INT,;"
    loaded = core.load_schema(sql, dialect="mysql")
    assert loaded.dialect == "mysql"
    query = "SELECT a FROM t"
    assert core.analyze_select(query, dialect="mysql", schema_sql=loaded) == (
        core.analyze_select(query, dialect="mysql", schema_sql=sql)
    )
    assert core.schema_skipped_objects(loaded, dialect="mysql") == [("table", "bad")]
    source = 'q = "--sql\\nSELECT a FROM t"\n'
    assert core.rewrite_source(source, core.Settings(dialect="mysql", schema_sql=loaded)) == (
        core.rewrite_source(source, core.Settings(dialect="mysql", schema_sql=sql))
    )


def test_a_loaded_schema_is_parsed_again_for_another_dialect() -> None:
    sql = "CREATE TABLE t (a INT3 ZEROFILL);"
    loaded = core.load_schema(sql, dialect="mysql")
    assert core.analyze_select("SELECT a FROM t", dialect="postgres", schema_sql=loaded) == (
        core.analyze_select("SELECT a FROM t", dialect="postgres", schema_sql=sql)
    )


def test_a_loaded_schema_carries_its_server_versions() -> None:
    source = "q = \"--sql\\nSELECT regexp_count('a', 'a') AS n\"\n"

    def gaps(schema: core.Schema) -> list[str]:
        found = core.check_source(source, core.Settings(schema_sql=schema))
        return [d["message"] for d in found if d["rule"] == "unknown-function"]

    needs = "function `regexp_count` needs PostgreSQL 15; this database allows >=14"
    assert gaps(core.load_schema("CREATE TABLE t (a INT);", version=">=14")) == [needs]
    assert gaps(core.load_schema(None, version=">=14")) == [needs]
    assert gaps(core.load_schema(None, version=">=15")) == []
    old = core.load_schema(None, version=">=14")
    project = core.load_schema(None, databases={"old": old}, version=">=15")
    routed = "q = \"--sql sqlty:db=old\\nSELECT regexp_count('a', 'a') AS n\"\n"
    found = core.check_source(routed, core.Settings(schema_sql=project))
    assert [d["message"] for d in found if d["rule"] == "unknown-function"] == [needs]
    assert gaps(project) == []
    with pytest.raises(ValueError, match="version must be a specifier"):
        core.load_schema(None, version="14")
