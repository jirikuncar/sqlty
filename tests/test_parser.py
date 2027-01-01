from __future__ import annotations

import re
from pathlib import Path

import pytest

import sqlty.core as core
from tests._json_shapes import json_shapes


class TestParser:
    def test_merge_without_returning_not_wrapped(self):
        source = 'q = "--sql\\nMERGE INTO t USING s ON t.id = s.id WHEN MATCHED THEN DELETE"'
        assert core.rewrite_source(source, core.Settings(untyped=True)) == source


class TestQueryInput:
    @pytest.mark.parametrize(
        ("sql", "expected"),
        [
            ("--sql\r\nSELECT id, name FROM users", "tuple[int, str]"),
            ("  --sql\nSELECT id, name FROM users", "tuple[int, str]"),
            ("--sql SELECT id FROM users", None),
        ],
    )
    def test_infer_type(self, sql: str, expected: str | None):
        schema = "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT NOT NULL);"
        assert core.infer_type(sql, dialect="mysql", schema_sql=schema) == expected


_KINDS = (
    Path(__file__).resolve().parent.parent / "rust/crates/sqlty-sql/src/analyzer/kind.rs"
).read_text()


def _function(name: str) -> str:
    start = _KINDS.index(f"fn {name}(")
    return _KINDS[start : _KINDS.index("\n}\n", start)]


def _names_by_kind(function: str) -> dict[str, str]:
    arms = re.findall(r"([^{}]+?)=>\s*(?:\{\s*)?(?:Some\()?Kind::(\w+)", _function(function))
    return {name: kind for names, kind in arms for name in re.findall(r'"(\w+)"', names)}


def _type_table() -> dict[str, str]:
    python = dict(re.findall(r'Kind::(\w+) => (?:\{\s*)?"([\w. |]+)"', _KINDS))
    python["Any"] = "typing.Any"
    names = {"INTERVAL": "Interval"}
    names |= _names_by_kind("common_kind") | _names_by_kind("postgres_kind")
    skipped = {"ENUM", "BIT", "VARBIT"}
    return {
        name: python[kind] for name, kind in names.items() if kind in python and name not in skipped
    }


@pytest.mark.parametrize("dialect", ["postgres", "mysql", "sqlite"])
@pytest.mark.parametrize(("sql_type", "python_type"), sorted(_type_table().items()))
def test_type_names(sql_type: str, python_type: str, dialect: str):
    if (sql_type, dialect) == ("TIME", "mysql"):
        python_type = "datetime.timedelta"
    if dialect == "sqlite" and python_type in (
        "bool",
        "datetime.date",
        "datetime.time",
        "datetime.datetime",
        "uuid.UUID",
    ):
        python_type = "int" if python_type == "bool" else "str"
    schema = f"CREATE TABLE t (c {sql_type} NOT NULL);"
    cast = core.infer_type(f"SELECT CAST(x AS {sql_type}) FROM t", dialect=dialect)
    column = core.infer_type("SELECT c FROM t", dialect=dialect, schema_sql=schema)
    if dialect != "postgres" and sql_type in _names_by_kind("postgres_kind"):
        assert column != f"tuple[{python_type}]"
        return
    assert cast == column == f"tuple[{python_type}]"
    expanded = core.expand_star("SELECT * FROM t", dialect=dialect, schema_sql=schema)
    assert expanded is not None
    if dialect == "postgres":
        assert expanded.startswith("SELECT c::")
    else:
        assert expanded == "SELECT c FROM t"


@pytest.mark.parametrize(
    ("sql", "expected"),
    [
        ("SELECT 1", True),
        ("DELETE FROM t RETURNING id", True),
        ("DELETE FROM t", False),
        ("CREATE TABLE t (a INT)", False),
        ("NOT VALID SQL", True),
        ("", False),
        ("SELECT id FROM t WHERE id = ?", True),
    ],
)
def test_returns_rows(sql: str, expected: bool):
    assert core.returns_rows(sql) is expected


@pytest.mark.parametrize("imports", ["", "import not_installed\n"])
def test_check_source_typeddict_inheritance_lines(imports: str):
    from sqlty.core import Settings, check_source

    source = imports + (
        "from typing import TypedDict\n"
        "from sqlty import SQL\n"
        "class Base(TypedDict, closed=True):\n"
        "    id: int\n"
        "class Middle(Base):\n"
        "    name: str\n"
        "class User(Middle):\n"
        "    pass\n"
        "class Other(Base, closed=False):\n"
        "    pass\n"
        'q = SQL[User]("--sql\\nSELECT id::INTEGER, name::TEXT FROM users")\n'
        'r = SQL[Other]("--sql\\nSELECT id::INTEGER FROM users")\n'
    )
    offset = len(imports.splitlines())
    assert [
        (d["line"], d["message"])
        for d in check_source(source, Settings(dialect="postgres"))
        if d["rule"] == "typeddict-inheritance"
    ] == [
        (5 + offset, "Middle cannot add key 'name' to closed base Base"),
        (9 + offset, "Other cannot set closed=False: base Base is closed"),
    ]


def test_json_shapes_of_a_broken_query_is_empty() -> None:
    assert json_shapes("SELEC (") == []
