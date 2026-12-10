from __future__ import annotations

import re
import sys

import pytest

from sqlty._core import add_json_types as rust_json_types

VERSION = sys.version_info[:2]
JSON_TYPES = "typing.TypedDict"
SCHEMA = "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, tags JSONB, born DATE NOT NULL);"


def same(source: str, **options: str) -> str:
    written = rust_json_types(
        source, json_types=JSON_TYPES, version=VERSION, schema_sql=SCHEMA, **options
    )
    assert (
        rust_json_types(
            written, json_types=JSON_TYPES, version=VERSION, schema_sql=SCHEMA, **options
        )
        == written
    ), written
    return written


def query(sql: str, row: str = "tuple[typing.Any]", wrapper: str = "SQL") -> str:
    return f'{wrapper}[{row}]("--sql\\n{sql}")'


OBJECT = "jsonb_build_object('n', 1, 'tags', jsonb_agg(name), 'who', jsonb_build_object('id', id))"

CASES = [
    f"import typing\nfrom sqlty import SQL\nq = {query(f'SELECT {OBJECT} AS doc FROM users')}\n",
    f"import typing\nfrom sqlty import SQL\nq = {query(f'SELECT {OBJECT} FROM users')}\n",
    f"from typing import Any\nfrom sqlty import SQL\nq = {query('SELECT to_jsonb(u) AS u FROM users u', 'tuple[Any]')}\n",
    f"import typing\nfrom sqlty import SQL\nDoc = 1\nq = {query(f'SELECT {OBJECT} AS doc FROM users')}\n",
    f"import typing\nfrom sqlty import SQL\nq = {query(f'SELECT {OBJECT} AS doc FROM users')}\nimport os\n",
    f"import typing\r\nfrom sqlty import SQL\r\nq = {query(f'SELECT {OBJECT} AS doc FROM users')}\r\n",
    f"import typing\nfrom sqlty import SQL\nq = {query(f'SELECT {OBJECT} AS doc FROM users')}",
    f"import typing\nfrom sqlty import SQL\nq = {query(f'SELECT {OBJECT} AS doc FROM users')}; import os",
    f"q = {query(f'SELECT {OBJECT} AS doc FROM users')}\n",
    f"import typing\nimport sqlty\nq = {query(f'SELECT {OBJECT} AS doc FROM users', wrapper='sqlty.SQL')}\n",
    "import typing\nfrom sqlty import SQL\n"
    f"q = {query('SELECT 1::INTEGER AS a, jsonb_build_object() AS b', 'tuple[int, typing.Any]')}\n",
    "import typing\nfrom sqlty import SQL\n"
    + f"q = {query('''SELECT jsonb_build_object('class', 1, 'a b', 2, 'é', 3, 'match', 4) AS d''')}\n",
    "import typing\nfrom sqlty import SQL\n"
    + f"q = {query('''SELECT jsonb_build_object('x', '{}'::jsonb, 'y', '[]'::jsonb, 'z', NULL) AS d''')}\n",
    "import typing\nfrom sqlty import SQL\n"
    + f"q = {query('''SELECT jsonb_object_agg(name, jsonb_build_object('n', id)) AS d FROM users''')}\n",
    f"import typing\nfrom sqlty import SQL\né = 'é'\nq = {query(f'SELECT {OBJECT} AS doc FROM users')}  # é\n",
    f"import typing\nfrom sqlty import SQL\nq = (\n    {query(f'SELECT {OBJECT} AS doc FROM users')},\n"
    f"    {query(f'SELECT {OBJECT} AS doc FROM users')},\n    {query('SELECT 1')},\n)\n",
    f"import typing\nfrom sqlty import SQL\nq = {query(f'SELECT {OBJECT} AS doc FROM users', 'typing.Any')}\n",
    "import typing\nfrom sqlty import SQL\n"
    f"q = {query('SELECT 1::INTEGER AS a, jsonb_build_object() AS b')}\n",
    f"import typing\nfrom sqlty import SQL\nq = {query('SELECT tags FROM users')}\n",
    "import typing\nfrom sqlty import SQL\n"
    + "".join(f"Doc{n} = 0\n" for n in ["", *range(2, 100)])
    + f"q = {query(f'SELECT {OBJECT} AS doc FROM users')}\n",
    f"import typing\nfrom sqlty import SQL\nq = {query('SELECT 1', 'list[typing.Any]')}\n",
    f"import typing\nfrom sqlty import SQL\nq = {query('NOT SQL')}\n",
    f"import typing\nfrom sqlty import SQL\nq = {query('''SELECT 'null'::jsonb AS d''')}\n",
    f"import typing\nfrom sqlty import SQL\nq = {query(f'SELECT {OBJECT} AS doc FROM users', 'tuple[int]')}\n",
    f"import typing\nfrom sqlty import SQL\ndel X\nq = {query(f'SELECT {OBJECT} AS doc FROM users')}\n",
    "import typing\nfrom sqlty import SQL\n"
    + f"q = {query('''SELECT jsonb_object_agg(name, id) AS a, jsonb_object_agg(name, name) AS b, jsonb_build_object('r', 1.5, 's', 'x'::text, 't', true) AS c FROM users''', 'tuple[int, typing.Any, typing.Any]')}\n",
    "def f(:\n",
    "",
]


# fmt: off
WRITTEN = {
    0: (["DocWho", "Doc"], ["tuple[Doc]"]),
    1: (["JsonbBuildObjectWho", "JsonbBuildObject"], ["tuple[JsonbBuildObject]"]),
    2: (["U"], ["tuple[U]"]),
    3: (["DocWho", "Doc2"], ["tuple[Doc2]"]),
    4: (["DocWho", "Doc"], ["tuple[Doc]"]),
    5: (["DocWho", "Doc"], ["tuple[Doc]"]),
    6: (["DocWho", "Doc"], ["tuple[Doc]"]),
    7: (["DocWho", "Doc"], ["tuple[Doc]"]),
    8: (["DocWho", "Doc"], ["tuple[Doc]"]),
    10: (["B"], ["tuple[int, B]"]),
    11: (["D"], ["tuple[D]"]),
    12: (["DX", "D"], ["tuple[D]"]),
    13: (["DValue"], ["tuple[dict[str, DValue] | None]"]),
    14: (["DocWho", "Doc"], ["tuple[Doc]"]),
    15: (["DocWho", "Doc"], ["tuple[Doc]", "tuple[Doc]", "tuple[typing.Any]"]),
    22: ([], ["tuple[None]"]),
    24: (["DocWho", "Doc"], ["tuple[Doc]"]),
    25: (["C"], ["tuple[int, dict[str, str | None] | None, C]"]),
}
UNCHANGED = [16, 17, 18, 20, 21, 23, 26, 27]
# fmt: on
GENERATED = re.compile(r"^(?:class (\w+)\(|(\w+) = typing\.TypedDict)", re.MULTILINE)


@pytest.mark.parametrize("index", WRITTEN)
def test_json_columns_get_a_row_type(index: int) -> None:
    written = same(CASES[index])
    classes = [a or b for a, b in GENERATED.findall(written)]
    rows = [row[:60] for row in re.findall(r"SQL\[(.*?)\]\(", written)]

    assert written != CASES[index]
    assert (classes, rows) == WRITTEN[index]


@pytest.mark.parametrize("index", UNCHANGED)
def test_queries_without_a_json_shape_are_left_alone(index: int) -> None:
    assert same(CASES[index]) == CASES[index]


@pytest.mark.parametrize("index", [9, 19])
def test_rewriting_twice_changes_nothing(index: int) -> None:
    same(CASES[index])


def test_a_class_is_written_once() -> None:
    source = same(CASES[0])
    assert source.count("# sqlty: generated") == 2
    assert same(source) == source
    reformatted = "import typing\nfrom sqlty import SQL\nq = " + query(
        "SELECT jsonb_build_object('a b', 1) AS doc"
    )
    written = same(reformatted + "\n")
    assert "Doc = typing.TypedDict('Doc', {'a b': int})" in written
    double = written.replace("'Doc', {'a b': int}", '"Doc", {"a b": int}').replace(
        "tuple[Doc]", "tuple[typing.Any]"
    )
    assert same(double).count("# sqlty: generated") == 1


def test_classes_are_named_in_source_order() -> None:
    inner = query("SELECT jsonb_build_object('a', 1) AS doc")
    outer = query("SELECT jsonb_build_object('b', 1) AS doc")
    source = f"import typing\nfrom sqlty import SQL\ndef f():\n    return {inner}\nq = {outer}\n"
    written = rust_json_types(source, json_types=JSON_TYPES, version=VERSION)
    assert "return SQL[tuple[Doc]]" in written and "q = SQL[tuple[Doc2]]" in written
