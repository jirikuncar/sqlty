"""Row checks in Rust (``sqlty_python::rows``).

Modules name their row types in ``SQL[Row](...)`` calls over a small schema; ``rust/fuzz``
(``checks``) generates more.
"""

from __future__ import annotations

import sys

import pytest

from sqlty._core import row_diagnostics

SCHEMA = """
CREATE TYPE mood AS ENUM ('sad', 'ok');
CREATE TYPE pair AS (a INT, b TEXT);
CREATE TABLE t (
    id INT PRIMARY KEY,
    name TEXT NOT NULL,
    note TEXT,
    score NUMERIC,
    ratio FLOAT8 NOT NULL,
    flag BOOLEAN NOT NULL,
    born DATE,
    seen TIMESTAMPTZ NOT NULL,
    feel mood NOT NULL,
    maybe mood,
    both pair,
    doc JSONB,
    tags TEXT[] NOT NULL,
    uid UUID
);
CREATE TABLE b (data BYTEA NOT NULL, at TIME NOT NULL, doc JSONB);
"""


def diagnosed(
    source: str,
    rules: dict[str, str] | None = None,
    coerce: frozenset[str] = frozenset(),
    import_style: str | None = None,
    module: str = "pkg.mod",
) -> int:
    """How many diagnostics Rust reports for ``source``."""
    rust = row_diagnostics(
        source,
        version=sys.version_info[:2],
        schema_sql=SCHEMA,
        rules=rules,
        import_style=import_style,
        module=module,
        coerce=sorted(coerce),
    )
    assert rust is not None
    return len(rust[0])


HEAD = "from sqlty import SQL\nfrom typing import Annotated, Literal, NamedTuple, TypedDict\n"
CASES = {
    "count": "class Row(TypedDict):\n    a: int\nq = SQL[Row]('--sql\\nSELECT id AS a, name AS b FROM t')\n",
    "type": "class Row(TypedDict):\n    a: str\nq = SQL[Row]('--sql\\nSELECT id AS a FROM t')\n",
    "nullable": "class Row(TypedDict):\n    a: str\nq = SQL[Row]('--sql\\nSELECT note AS a FROM t')\n",
    "position": "class Row(NamedTuple):\n    a: int\nq = SQL[Row]('--sql\\nSELECT id AS b FROM t')\n",
    "literal": (
        "class Row(TypedDict):\n    a: Literal['a']\n"
        "q = SQL[Row]('--sql\\nSELECT CASE WHEN flag THEN \\'a\\' ELSE \\'b\\' END AS a FROM t')\n"
    ),
    "json": (
        "class Row(TypedDict):\n    a: dict[str, str]\n"
        "q = SQL[Row]('--sql\\nSELECT json_build_object(\\'a\\', id) AS a FROM t')\n"
    ),
    "alias": "type Pair = tuple[int, int]\nq = SQL[Pair]('--sql\\nSELECT id, name FROM t')\n",
    "generic": (
        "class Row[T](TypedDict):\n    a: T\nq = SQL[Row[str]]('--sql\\nSELECT id AS a FROM t')\n"
    ),
    "own base": (
        "class Row(TypedDict):\n    a: int\nclass Row(Row):\n    b: str\n"
        "q = SQL[Row]('--sql\\nSELECT id AS a FROM t')\n"
    ),
    "empty literal": "type Row = Literal[()]\nq = SQL[Row]('--sql\\nSELECT id, name FROM t')\n",
    "starred argument": (
        "class Row[T](TypedDict):\n    a: T\n    v: list[T | None]\n"
        "q = SQL[Row[*Ts]]('--sql\\nSELECT name AS a, json_build_array(note) AS v, id AS z FROM t')\n"
    ),
    "argument in an attribute": (
        "class Row[T](TypedDict):\n    v: Annotated[int, T.x]\n"
        "q = SQL[Row[1]]('--sql\\nSELECT json_build_object(\\'a\\', note) AS v FROM t')\n"
    ),
    "argument as a target": (
        "class Row[T](TypedDict):\n    v: Annotated[int, [x for T in y]]\n"
        "q = SQL[Row[int | str]]('--sql\\nSELECT json_build_object(\\'a\\', note) AS v FROM t')\n"
    ),
    "deep argument": (
        f"class Row[T](TypedDict):\n    a: int\n    w: {'list[' * 120}T{']' * 120}\n"
        f"q = SQL[Row[{'list[' * 120}int{']' * 120}]]"
        "('--sql\\nSELECT name AS a, json_build_array(id) AS w FROM t')\n"
    ),
    "parameter beside a mark": (
        "class Row[T](TypedDict):\n    a: T\n    b: Annotated[str, 'T\u00bd', 'T\u0301']\n"
        "q = SQL[Row[str]]('--sql\\nSELECT name AS a, id AS b FROM t')\n"
    ),
    "composite": (
        "class Inner(TypedDict):\n    a: str\n    b: str\nclass Row(TypedDict):\n    a: Inner\n"
        "q = SQL[Row]('--sql\\nSELECT both AS a FROM t')\n"
    ),
}


@pytest.mark.parametrize("source", CASES.values(), ids=CASES.keys())
def test_cases(source: str) -> None:
    assert diagnosed(HEAD + source) >= 1


QUIET = {
    "literal row": "type Row = Literal['a']\nq = SQL[Row]('--sql\\nSELECT id, name FROM t')\n",
    "literal row inline": "q = SQL[Literal['a']]('--sql\\nSELECT id FROM t')\n",
    "generic row": "type Row = list[int]\nq = SQL[Row]('--sql\\nSELECT id FROM t')\n",
    "generic of an attribute": "import typing\nq = SQL[typing.List[int]]('--sql\\nSELECT id FROM t')\n",
}


@pytest.mark.parametrize("source", QUIET.values(), ids=QUIET.keys())
def test_quiet_cases(source: str) -> None:
    assert diagnosed(HEAD + source) == 0


OBJECT = "json_build_object('a', id, 'b', name, 'c', ratio, 'd', flag)"
JSON = {
    "object": OBJECT,
    "array": "json_build_array(id, name)",
    "map": "jsonb_object_agg(name, id)",
    "objects": f"json_agg({OBJECT})",
    "optional": "json_build_object('a', CASE WHEN flag THEN id END)",
    "omitted": "CASE WHEN flag THEN json_build_object('a', 'x') ELSE json_build_object('b', 1) END",
    "nullable items": "json_build_array(note)",
    "deep": "json_build_array(" * 34 + "id" + ")" * 34,
    "string": "to_json(name)",
    "number": "to_json(ratio)",
    "boolean": "to_json(flag)",
    "null": "to_json(note)",
    "any": "doc",
}
ANNOTATIONS = [
    "int",
    "str",
    "bool",
    "float",
    "Decimal",
    "Any",
    "object",
    "typing.Optional[str]",
    "Optional[int]",
    "Union[int, str]",
    "Annotated[int, 'x']",
    "Literal[1, None]",
    "Literal[1]",
    "'int | None'",
    "'int |'",
    "None",
    "list[int]",
    "list[str | None]",
    "list[str]",
    "list[Literal['a', None]]",
    "list[Literal['a']]",
    "list[Any]",
    "list[" * 34 + "int" + "]" * 34,
    "int | " * 34 + "str",
    "Sequence",
    "tuple[int, str]",
    "dict[str, int]",
    "dict[int, str]",
    "dict",
    "dict[str]",
    "Mapping[str, str]",
    "dict[str, list[int]]",
    "Inner",
    "list[Inner]",
    "dict[str, Inner]",
    "Open",
    "Closed",
    "Model",
    "Elsewhere",
]
DEFS = (
    "import typing\nfrom decimal import Decimal\nfrom typing import Any, Optional, Sequence, Union, Mapping\n"
    "from pydantic import BaseModel\nfrom elsewhere import Elsewhere\n"
    "class Inner(TypedDict):\n    a: str\n    b: int\n    e: int\n"
    "class Open(TypedDict, extra_items=int):\n    a: int\n"
    "class Closed(TypedDict, total=False):\n    b: str\n"
    "class Model(BaseModel):\n    a: str\n"
)


@pytest.mark.parametrize("shape", JSON.values(), ids=JSON.keys())
def test_json_shapes(shape: str) -> None:
    fields = "".join(f"    f{i}: {annotation}\n" for i, annotation in enumerate(ANNOTATIONS))
    select = ", ".join(f"{shape} AS f{i}" for i in range(len(ANNOTATIONS)))
    query = f'q = SQL[Row]("--sql\\nSELECT {select} FROM t")\n'
    source = f"{DEFS}class Row(TypedDict):\n{fields}{query}"
    assert diagnosed(HEAD + source) >= 1


def test_json_shapes_of_a_module_without_typing_names() -> None:
    source = (
        "import typing\nfrom sqlty import SQL\nclass Inner(typing.TypedDict):\n    a: str\n"
        "class Row(typing.TypedDict):\n    v: Inner\n"
        "q = SQL[Row](\"--sql\\nSELECT json_build_object('a', id) AS v FROM t\")\n"
    )
    assert diagnosed(source) == 1


def test_bare_wrapper_with_a_module_import() -> None:
    assert diagnosed("import sqlty\n" + HEAD + CASES["type"], import_style="import sqlty") == 1


def test_empty_module_name() -> None:
    source = (
        "from typing import NewType\nUserId = NewType('UserId', int)\n"
        "class Row(TypedDict):\n    a: UserId | None\n"
        "q = SQL[Row]('--sql\\nSELECT id AS a FROM t')\n"
    )
    assert diagnosed(HEAD + source, {"redundant-optional": "error"}, module="") == 1
