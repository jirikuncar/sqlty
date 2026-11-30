"""The whole check of a module in Rust (``sqlty_python::check``).

Modules define helpers and call them, run queries on driver connections, write ``--sql``
t-strings and declare ``SQL[R, P]``; ``rust/fuzz`` (``checks``) generates more.
"""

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
) -> int:
    """How many diagnostics Rust reports for ``source``, -1 where it declines it."""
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
    return -1 if found is None else len(found[0])


CASES = {
    "count": "    cur.execute('SELECT id FROM t WHERE id = %s')\n",
    "type": "    cur.execute('SELECT id FROM t WHERE id = %s', (b'x',))\n",
    "single": "    cur.execute('SELECT id FROM t WHERE id = %s', 1)\n",
    "extra": "    cur.execute('SELECT id FROM t WHERE id = %(a)s', {'a': 1, 'z': 2})\n",
    "helper row": "    run('SELECT id, name FROM t', int)\n",
    "helper params": "    run('SELECT id FROM t WHERE id = %s', int, (b'x',))\n",
    "dynamic": "    run(f'SELECT {n}', int)\n",
    "declared": "    SQL[Row, tuple[int, str]]('--sql\\nSELECT id, name FROM t WHERE id = %s')\n",
    "names": "    run('SELECT nope FROM t', int)\n",
    "unparsed": "    run('SELEC', int)\n",
    "template": '    t"--sql\\nSELECT id FROM t WHERE id = {s}"\n',
    "literals": "    run('--sql\\nSELECT id FROM t', int)\n    'a' F'{n:>{s}}'\n    '' F'{n}'\n"
    "    t'{q:>3}'\n    run('SELECT nope FROM t', int)\n",
}


@pytest.mark.parametrize("call", CASES.values(), ids=CASES.keys())
def test_cases(call: str) -> None:
    driver = "aiosqlite" if "f'" in call else "psycopg"
    found = diagnosed((HEAD + HELPERS[0] + SETUP + call).replace("DRIVER", driver))
    assert found >= (driver == "psycopg")  # dynamic-query is off by default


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
        "    cur.execute(SQL[Row, tuple[int, list[int]]]('--sql\\nSELECT id, name FROM t "
        "WHERE id = %s AND id = ANY(%s)'), (1, []))\n"
        "    cur.execute(SQL[Row, tuple[int, list[int]]]('--sql\\nSELECT id, name FROM t "
        "WHERE id = %s AND id = ANY(%s)'), (b'x', 'x'))\n",
        1,
    ),
    "declared variable": (
        "    p = SQL[Row, tuple[int, list[int]]]('--sql\\nSELECT id, name FROM t "
        "WHERE id = %s AND id = ANY(%s)')\n    cur.execute(p, (1, []))\n    cur.execute(p, (b'x', 'x'))\n",
        1,
    ),
    "number twice": ("    await pg.fetch('SELECT id FROM t WHERE id = $1 OR id = $1', b'x')\n", 1),
    "empty query": ("    cur.execute('')\n    run('', int)\n", 0),
    "not a format field": ("    cur.execute('SELECT {x.y}')\n", 0),
    "qualified any": (
        "    sqlty.SQL[Any]('--sql\\nSELECT 1')\n    x.SQL[Any]('--sql\\nSELECT 1')\n",
        0,
    ),
}


@pytest.mark.parametrize(("call", "count"), CALLS.values(), ids=CALLS.keys())
def test_calls(call: str, count: int) -> None:
    assert diagnosed((HEAD + HELPERS[0] + SETUP + call).replace("DRIVER", "psycopg")) == count


DECLARED = {
    "types": "    SQL[Row, tuple[Union[int, str], Optional[bytes], list[int], list[None], "
    "datetime.time, Annotated[Any, 1], 'Any', datetime.timedelta]]('--sql\\nSELECT id, name "
    "FROM t WHERE id = %s AND name = %s AND id = ANY(%s) AND id = ANY(%s) AND %s::TIME IS NULL "
    "AND %s::JSONB IS NULL AND %s::BYTEA IS NULL AND %s::INTERVAL IS NULL')\n",
    "named": "    class P(TypedDict):\n        a: int\n        b: bytes\n"
    "    SQL[Row, P]('--sql\\nSELECT id, name FROM t WHERE id = %(a)s AND name = %(b)s')\n",
    "shapes": "    NOSQL[a, b]\n    SQL[a, b, c]('--sql\\nSELECT 1')\n"
    "    x.SQL[Row, P]('--sql\\nSELECT 1')\n    SQL[Row, P](QUERY)\n",
    "unparsed": "    SQL[Row, tuple[int]]('--sql\\nSELEC nope %s')\n",
    "key twice": "    SQL[Row, Twice]('--sql\\nSELECT id FROM t WHERE id = %(a)s OR id = %(a)s')\n",
    "inherited": "    SQL[Row, Child]('--sql\\nSELECT id FROM t WHERE id = %(a)s AND id = %(b)s')\n",
}
DICTS = "class Twice(TypedDict):\n    a: int\n    a: str\nclass Child(Twice):\n    b: int\n"


@pytest.mark.parametrize("call", DECLARED.values(), ids=DECLARED.keys())
def test_declared_params(call: str) -> None:
    head = HEAD.replace("DRIVER", "psycopg") + "from typing import Optional, Union\n" + DICTS
    assert diagnosed(head + HELPERS[0] + SETUP.replace("DRIVER", "psycopg") + call) >= 1


def test_sqruff_of_a_module_that_does_not_parse() -> None:
    source = (
        "from sqlty import SQL\nx = (\nq = SQL[tuple[str, int]]('''--sql\n"
        "SELECT name, COUNT(*) AS n FROM users\nGROUP BY 1\nORDER BY name''')\n"
    )
    assert diagnosed(source, rules={"sqruff": "warn"}) == 2
    assert diagnosed("x = (\n", rules={"sqruff": "warn"}) == 0
