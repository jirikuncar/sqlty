from __future__ import annotations

import sys

import pytest

from sqlty._core import load_schema, module_diagnostics
from tests.test_rust_rows import SCHEMA

HEAD = """\
import datetime, decimal, uuid
import DRIVER, sqlite3, asyncpg
import sqlty
from typing import Annotated, Any, Literal, NamedTuple, TypedDict, overload
from sqlty import SQL, NoParams
"""
HELPERS = [
    "def run[T](q: Annotated[str, SQL], t: type[T], params=None) -> list[T]: ...\n",
    "def run[T](q: Annotated[str, SQL], t: type[T], /, *args) -> T: ...\n",
    "def run(q: 'Annotated[str, SQL]', **params): ...\n",
    "def run(sql: Annotated[str, sqlty.SQL], parameters=()): ...\n",
    "def run(*, q: Annotated[str, SQL], t: 'type[T]' = int, args=()) -> 'T | None': ...\n",
    "@overload\ndef run(q: Annotated[str, SQL]) -> None: ...\n@overload\n"
    "def run[T](q: Annotated[str, SQL], t: type[T]) -> T: ...\n",
    "def run(q: Annotated[str, Other], t=None): ...\n",
    "def outer(q: Annotated[str, SQL]):\n    return run(q, int)\n",
    "def other(text, q: Annotated[str, SQL] = 'SELECT 1', *params): ...\n",
    "class Db:\n"
    "    def one[T](self, q: Annotated[str, SQL], t: type[T], params=()) -> T: ...\n"
    "    @staticmethod\n    def st(q: Annotated[str, SQL], *args): ...\n"
    "    @classmethod\n    def cl[T](cls, q: Annotated[str, SQL], t: type[T], **params) -> T: ...\n"
    "    def use(self):\n        self.db = Db()\n"
    "        return self.one('SELECT id, name FROM t WHERE id = %s', Row, (1,)), "
    "self.db.one('SELECT nope FROM t', int)\n",
    "db = Db()\nrepo: Db = make()\n",
]
SETUP = """\
QUERY = "SELECT id FROM t"
type Pair = tuple[int, str]
class Row(TypedDict):
    id: int
    name: str
conn = DRIVER.connect("")
cur = conn.cursor()
lite = sqlite3.connect("")
async def main(n: int, s: str, q: str, pg: asyncpg.Connection, *rest):
"""


SCHEMAS = {dialect: load_schema(SCHEMA, dialect=dialect) for dialect in ("postgres", "sqlite")}


def diagnosed(
    source: str,
    dialect: str = "postgres",
    rules: dict[str, str] | None = None,
    untyped: bool = False,
    schema: bool = True,
) -> list[str]:
    found = module_diagnostics(
        source,
        version=sys.version_info[:2],
        dialect=dialect,
        schema_sql=SCHEMAS[dialect] if schema else None,
        rules=rules,
        import_style=None,
        untyped=untyped,
        module="pkg.mod",
    )
    assert found is not None
    return [diagnostic["rule"] for diagnostic in found[0]]


# fmt: off
CASES = {
    "count": ("    cur.execute('SELECT id FROM t WHERE id = %s')\n", ["param-count-mismatch"]),
    "type": ("    cur.execute('SELECT id FROM t WHERE id = %s', (b'x',))\n", ["param-type-mismatch"]),
    "fits": ("    cur.execute('SELECT id FROM t WHERE id = %s', (1,))\n", []),
    "single": ("    cur.execute('SELECT id FROM t WHERE id = %s', 1)\n", ["param-type-mismatch"]),
    "extra": ("    cur.execute('SELECT id FROM t WHERE id = %(a)s', {'a': 1, 'z': 2})\n", ["extra-param"]),
    "helper row": ("    run('SELECT id, name FROM t', int)\n", ["column-count-mismatch"]),
    "helper params": ("    run('SELECT id FROM t WHERE id = %s', int, (b'x',))\n", ["param-type-mismatch"]),
    "dynamic": ("    run(f'SELECT {n}', int)\n", []),
    "declared": ("    SQL[Row, tuple[int, str]]('--sql\\nSELECT id, name FROM t WHERE id = %s')\n", ["params-type-mismatch"]),
    "declared fits": ("    SQL[tuple[int, str], tuple[int]]('--sql\\nSELECT id, name FROM t WHERE id = %s')\n", []),
    "names": ("    run('SELECT nope FROM t', int)\n", ["unknown-column"]),
    "unparsed": ("    run('SELEC', int)\n", ["unparsed-query"]),
    "not a format field": ("    cur.execute('SELECT {x.y}')\n", ["unparsed-query"]),
    "template": ('    t"--sql\\nSELECT id FROM t WHERE id = {s}"\n', ["stale-rewrite"]),
    "literals": (
        "    run('--sql\\nSELECT id FROM t', int)\n    'a' F'{n:>{s}}'\n    '' F'{n}'\n"
        "    t'{q:>3}'\n    run('SELECT nope FROM t', int)\n",
        ["unknown-column"],
    ),
}
# fmt: on


@pytest.mark.parametrize(("call", "rules"), CASES.values(), ids=CASES.keys())
def test_cases(call: str, rules: list[str]) -> None:
    driver = "aiosqlite" if "f'" in call else "psycopg"

    assert diagnosed((HEAD + HELPERS[0] + SETUP + call).replace("DRIVER", driver)) == rules


CALLS = {
    "any row": (
        "    run(q, Annotated[Any, 1])\n    run(q, 'Annotated[Any, 1]')\n    run(q, Annotated[Any])\n",
        0,
    ),
    "key twice": (
        "    cur.execute('SELECT id FROM t WHERE id = %(a)s OR id = %(a)s', {'a': 1, 'a': b'x'})\n",
        1,
    ),
    "typed values": (
        "    cur.execute('SELECT 1 FROM b WHERE data = %s AND at = %s AND doc = %s', "
        "(b'x', datetime.time(1), 1))\n"
        "    cur.execute('SELECT 1 FROM b WHERE data = %s AND at = %s', (1, 1))\n",
        2,
    ),
    "declared fit": (
        "    cur.execute(SQL[tuple[int, str], tuple[int, list[int]]]('--sql\\nSELECT id, name FROM t "
        "WHERE id = %s AND id = ANY(%s)'), (1, []))\n"
        "    cur.execute(SQL[tuple[int, str], tuple[int, list[int]]]('--sql\\nSELECT id, name FROM t "
        "WHERE id = %s AND id = ANY(%s)'), (b'x', 'x'))\n",
        1,
    ),
    "declared variable": (
        "    p = SQL[tuple[int, str], tuple[int, list[int]]]('--sql\\nSELECT id, name FROM t "
        "WHERE id = %s AND id = ANY(%s)')\n    cur.execute(p, (1, []))\n    cur.execute(p, (b'x', 'x'))\n",
        1,
    ),
    "number twice": ("    await pg.fetch('SELECT id FROM t WHERE id = $1 OR id = $1', b'x')\n", 1),
    "empty query": ("    cur.execute('')\n    run('', int)\n", 0),
    "qualified any": (
        "    sqlty.SQL[Any]('--sql\\nSELECT 1')\n    x.SQL[Any]('--sql\\nSELECT 1')\n",
        0,
    ),
}


@pytest.mark.parametrize(("call", "count"), CALLS.values(), ids=CALLS.keys())
def test_calls(call: str, count: int) -> None:
    found = diagnosed((HEAD + HELPERS[0] + SETUP + call).replace("DRIVER", "psycopg"))

    assert found == ["param-type-mismatch"] * count


# fmt: off
DECLARED = {
    "types": (
        "    SQL[Row, tuple[Union[int, str], Optional[bytes], list[int], list[None], "
        "datetime.time, Annotated[Any, 1], 'Any', datetime.timedelta]]('--sql\\nSELECT id, name "
        "FROM t WHERE id = %s AND name = %s AND id = ANY(%s) AND id = ANY(%s) AND %s::TIME IS NULL "
        "AND %s::JSONB IS NULL AND %s::BYTEA IS NULL AND %s::INTERVAL IS NULL')\n",
        ["params-type-mismatch"],
    ),
    "named": (
        "    class P(TypedDict):\n        a: int\n        b: bytes\n"
        "    SQL[Row, P]('--sql\\nSELECT id, name FROM t WHERE id = %(a)s AND name = %(b)s')\n",
        ["params-type-mismatch"],
    ),
    "shapes": (
        "    NOSQL[a, b]\n    SQL[a, b, c]('--sql\\nSELECT 1')\n"
        "    x.SQL[Row, P]('--sql\\nSELECT 1')\n    SQL[Row, P](QUERY)\n",
        ["column-count-mismatch"],
    ),
    "unparsed": ("    SQL[Row, tuple[int]]('--sql\\nSELEC nope %s')\n", ["unparsed-query"]),
    "key twice": (
        "    SQL[tuple[int], Twice]('--sql\\nSELECT id FROM t WHERE id = %(a)s OR id = %(a)s')\n"
        "    SQL[tuple[int], Twice]('--sql\\nSELECT id FROM t WHERE name = %(a)s')\n",
        [],
    ),
    "inherited": (
        "    SQL[tuple[int], Child]('--sql\\nSELECT id FROM t WHERE id = %(a)s AND name = %(b)s')\n",
        ["params-type-mismatch"],
    ),
    "inherited fits": (
        "    SQL[tuple[int], Child]('--sql\\nSELECT id FROM t WHERE id = %(a)s AND id = %(b)s')\n",
        [],
    ),
}
# fmt: on
DICTS = "class Twice(TypedDict):\n    a: int\n    a: str\nclass Child(Twice):\n    b: int\n"


@pytest.mark.parametrize(("call", "rules"), DECLARED.values(), ids=DECLARED.keys())
def test_declared_params(call: str, rules: list[str]) -> None:
    head = HEAD.replace("DRIVER", "psycopg") + "from typing import Optional, Union\n" + DICTS

    found = diagnosed(head + HELPERS[0] + SETUP.replace("DRIVER", "psycopg") + call)

    assert found == rules


def test_sqruff_of_a_module_that_does_not_parse() -> None:
    source = (
        "from sqlty import SQL\nx = (\nq = SQL[tuple[str, int]]('''--sql\n"
        "SELECT name, COUNT(*) AS n FROM users\nGROUP BY 1\nORDER BY name''')\n"
    )
    assert diagnosed(source, rules={"sqruff": "warn"}) == ["unknown-table", "sqruff"]
    assert diagnosed("x = (\n", rules={"sqruff": "warn"}) == []
