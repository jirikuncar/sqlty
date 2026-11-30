"""Helper calls found in Rust (``sqlty_python::helpers``).

The corner cases pin down how a call is resolved where a name is bound more than once or
an import is unusual; the expected calls document the behaviour. ``rust/fuzz`` (``checks``)
mixes those imports and calls in every block kind.
"""

from __future__ import annotations

import pytest

from sqlty.core import HelperIndex, ParsedSource, helper_sites

HEADER = "from typing import Annotated\nfrom sqlty import SQL\n"
DB = HEADER + (
    ""
    "def fetch_all[T](query: Annotated[str, SQL], form: type[T], /, **params: object) -> list[T]: ...\n"
    "def execute(query: Annotated[str, SQL], params: tuple[object, ...] = ()) -> None: ...\n"
    "class Db:\n"
    "    def fetch(self, query: Annotated[str, SQL], *args: object) -> None: ...\n"
    "    @staticmethod\n"
    "    def run(query: Annotated[str, SQL]) -> None: ...\n"
    "    @classmethod\n"
    "    def make(cls, query: Annotated[str, SQL]) -> None: ...\n"
)
OTHER = HEADER + "def fetch_all(query: Annotated[str, SQL], /) -> None: ...\n"
PACKAGE = "from .db import fetch_all as fa, Db\nfrom . import db\n"


@pytest.fixture(scope="module")
def index() -> HelperIndex:
    found = HelperIndex()
    assert found.add("pkg.db", DB)
    assert found.add("other", OTHER)
    found.add("pkg", ParsedSource(PACKAGE, "pkg.__init__"))
    return found


def both(text: str, index: HelperIndex, module: str = "app.use") -> list[tuple[int, str | None]]:
    """The line and query of each helper call of ``text``: where its literal query starts."""
    parsed = ParsedSource(text, module)
    return [
        (
            parsed.position(start)[0] if start is not None else lines and lines[0],
            next(iter(queries), None),
        )
        for lines, queries, _, start in helper_sites(parsed, index)
    ]


CASES = {
    # A local definition does not shadow an imported helper: resolution is by imports only.
    "local def keeps the import": (
        "from pkg.db import fetch_all\ndef fetch_all(q, t): ...\nfetch_all('SELECT 1', int)\n",
        [(3, "SELECT 1")],
    ),
    "assignment keeps the import": (
        "from pkg.db import fetch_all\nfetch_all = print\nfetch_all('SELECT 1', int)\n",
        [(3, "SELECT 1")],
    ),
    # Of two imports binding one name, the later in `ast.walk` order (breadth first) wins,
    # whichever branch runs.
    "later import wins": (
        "from pkg.db import fetch_all\nfrom other import fetch_all\nfetch_all('SELECT 1')\n",
        [(3, "SELECT 1")],
    ),
    "deeper import wins over an earlier shallow one": (
        "try:\n    from other import fetch_all\nexcept ImportError:\n    pass\n"
        "from pkg.db import fetch_all\nfetch_all('SELECT 1', int)\n",
        [(6, "SELECT 1")],
    ),
    "type checking import": (
        "from typing import TYPE_CHECKING\nif TYPE_CHECKING:\n    from pkg.db import execute\n"
        "execute('SELECT 1')\n",
        [(4, "SELECT 1")],
    ),
    # An import in a function binds the name for the whole file.
    "function level import is file wide": (
        "def f():\n    from pkg.db import execute\nexecute('SELECT 1')\n",
        [(3, "SELECT 1")],
    ),
    "module import": (
        "import pkg.db\nimport pkg.db as d\nfrom pkg import db\n"
        "pkg.db.execute('SELECT 1')\nd.execute('SELECT 2')\ndb.execute('SELECT 3')\n",
        [(4, "SELECT 1"), (5, "SELECT 2"), (6, "SELECT 3")],
    ),
    # `HelperIndex.names` holds the names a package re-exports a helper as.
    "package re-export under another name": (
        "from pkg import fa\nimport pkg\nfa('SELECT 1', int)\npkg.fa('SELECT 2', int)\n",
        [(3, "SELECT 1"), (4, "SELECT 2")],
    ),
    "package re-export, file also naming the helper": (
        "from pkg import fa\nimport pkg\nfa('SELECT 1', int)\npkg.fa('SELECT 2', int)\n"
        "# fetch_all\n",
        [(3, "SELECT 1"), (4, "SELECT 2")],
    ),
    "star import is not followed": ("from pkg.db import *\nexecute('SELECT 1')\n", []),
    "dynamic import is not followed": (
        "import importlib\nimportlib.import_module('pkg.db').execute('SELECT 1')\n"
        "__import__('pkg.db').db.execute('SELECT 2')\n",
        [],
    ),
    "relative import": ("from .db import execute\nexecute('SELECT 1')\n", []),
    # `sqlty.drivers.psycopg.execute` is not the helper `execute` of the index.
    "driver helper of the same name": (
        "from sqlty.drivers.psycopg import execute\nexecute(conn, 'SELECT 1')\n",
        [],
    ),
    "asyncpg driver helper of the same name": (
        "from sqlty.drivers.asyncpg import execute\nexecute(conn, 'SELECT 1')\n",
        [],
    ),
    "methods": (
        "from pkg.db import Db\n"
        "Db.run('SELECT 1')\nDb.make('SELECT 2')\nDb.fetch('SELECT 3')\n"
        "db: Db = Db()\ndb.fetch('SELECT 4', 1)\n"
        "class Repo:\n"
        "    def __init__(self):\n        self.db = Db()\n"
        "    def go(self):\n        self.db.fetch('SELECT 5')\n"
        "    @staticmethod\n    def stat(self):\n        self.db.fetch('SELECT 6')\n",
        [(2, "SELECT 1"), (3, "SELECT 2"), (6, "SELECT 4"), (11, "SELECT 5")],
    ),
    # A class body never mentioning a helper name is skipped, as `ParsedSource.calls_to` does.
    "aliased call in a scope that never names the helper": (
        "from pkg.db import execute as run\ndef f():\n    run('SELECT 1')\nrun('SELECT 2')\n",
        [(3, "SELECT 1"), (4, "SELECT 2")],
    ),
    "keywords and starred arguments": (
        "from pkg.db import execute, fetch_all\n"
        "execute(query='SELECT 1', params=(1, 'a'))\nexecute(*q)\n"
        "fetch_all('SELECT 2', int, a=1, **k)\nfetch_all('SELECT 3', int, a=1.5)\n",
        [(2, "SELECT 1"), (4, "SELECT 2"), (5, "SELECT 3")],
    ),
    "implicit concatenation and multiline rows": (
        "from pkg.db import fetch_all\nrows = fetch_all(\n    'SELECT 1'\n    ' AS a',\n"
        "    tuple[\n        int\n    ],\n)\n",
        [(3, "SELECT 1 AS a")],
    ),
    # `ast` reads a newline in a string as `\n`, however the file spells it.
    "triple-quoted query": (
        'from pkg.db import execute\nexecute("""SELECT\n    1""")\n',
        [(2, "SELECT\n    1")],
    ),
    "unicode before the row": (
        "from pkg.db import fetch_all\nx = 'žluť'; rows = fetch_all('SELECT 1', tuple[int])\n",
        [(2, "SELECT 1")],
    ),
    "name not passed to the method": (
        "from pkg.db import execute\nclass Repo:\n    def go(self, q):\n        execute(other)\n",
        [(None, None)],
    ),
    "starred arguments of a method": (
        "from pkg.db import Db\ndb: Db = Db()\ndb.fetch('SELECT %s', *args)\n",
        [(3, "SELECT %s")],
    ),
    # CPython and ruff both normalize identifiers (NFKC), but `HelperIndex.mentions` reads the
    # raw text, so a call spelled with compatibility characters is never looked for.
    "compatibility characters": (
        "from pkg.db import ｅｘｅｃｕｔｅ\nｅｘｅｃｕｔｅ('SELECT 1')\n",
        [],
    ),
}


@pytest.mark.parametrize(("text", "expected"), CASES.values(), ids=CASES.keys())
def test_corner_cases(text: str, expected: list[tuple[int, str]], index: HelperIndex) -> None:
    assert both(text, index) == expected
    assert both(text.replace("\n", "\r\n"), index) == expected
    assert both(text.replace("\n", "\r"), index) == expected


def test_a_file_defining_helpers_calls_them(index: HelperIndex) -> None:
    text = DB + "fetch_all('SELECT 1', int)\n"
    assert both(text, index, "pkg.db") == [(len(text.splitlines()), "SELECT 1")]
