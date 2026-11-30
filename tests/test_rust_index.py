"""The check of a module against the other modules of a tree, in Rust.

Packages define helpers, row types and aliases, re-export them, import each other in
cycles and register configured functions; a module using them is checked with their
``index``. ``rust/fuzz`` (``checks``) generates more.
"""

from __future__ import annotations

import subprocess
import sys
from concurrent.futures import ThreadPoolExecutor
from pathlib import Path

import pytest

from sqlty import _core
from sqlty.core import HelperIndex, ParsedSource, Settings, check_source
from tests.test_rust_check import SCHEMAS

DB = [
    "def run[T](q: Annotated[str, SQL], t: type[T], params=None) -> list[T]: ...\n",
    "def run(q: Annotated[str, SQL], *args): ...\n",
    "def fetch(sql: Annotated[str, sqlty.SQL], t=None, **params): ...\n",
    "def plain(query, row=None, params=()): ...\n",
    "@overload\ndef plain(query) -> None: ...\n@overload\ndef plain(query, row) -> int: ...\n",
    "class Db:\n"
    "    def one[T](self, q: Annotated[str, SQL], t: type[T], params=()) -> T: ...\n"
    "    @staticmethod\n    def st(q: Annotated[str, SQL], *args): ...\n"
    "    @classmethod\n    def cl[T](cls, q: Annotated[str, SQL], t: type[T], **params) -> T: ...\n"
    "    def raw(self, query, row=None, *params): ...\n",
    "from .types import Row, UserId\n",
    "from pkg import types\n",
]
TYPES = [
    "UserId = NewType('UserId', int)\n",
    "AdminId = NewType('AdminId', UserId)\n",
    "type Name = str\n",
    "Plain = str\nAlias: TypeAlias = Plain\n",
    "Status = Literal['new', 'old']\n",
    "class Row(TypedDict):\n    id: UserId\n    name: Name\n",
    "class Row(TypedDict):\n    id: int\n    name: 'Other'\n",
    "class Wide(Row):\n    note: Alias | None\n",
    "class Point(NamedTuple):\n    id: int\n    name: str\n",
    "from .more import Other, Loop\n",
    "from . import more\n",
    "Back = Loop\n",
    "class Gen[T](TypedDict):\n    id: T\n    name: str\n",
    "class P(TypedDict):\n    a: int\n",
]
INIT = [
    "from .db import run, fetch, plain, Db\n",
    "from .db import run as go, Db as Database\n",
    "from .types import Row, UserId, Name, Status, Wide\n",
    "from .more import Deep as Row, Other\n",
    "from . import db, types\n",
    "from . import db as store\n",
    "import pkg.more\n",
]
REGISTER = [
    ("pkg.db.plain", "query", "row", None),
    ("pkg.db.plain", "query", None, "other"),
    ("pkg.plain", "query", "row", None),
    ("pkg.db.Db.raw", "query", "row", None),
    ("pkg.Database.raw", "query", "row", "other"),
    ("pkg.db.missing", "query", "row", None),
    ("pkg.db.run", "q", "t", None),
    ("else.where.run", "sql", None, None),
    ("pkg.db.plain", "nope", "row", None),
]
HEAD = """\
import sqlty
from typing import Annotated, Any, Literal, NamedTuple, NewType, TypeAlias, TypedDict, overload
from sqlty import SQL
"""


def diagnosed(
    modules: dict[str, str],
    registered: list[tuple[str, str, str | None, str | None]],
    dialect: str = "postgres",
    rules: dict[str, str] | None = None,
    variants: int | None = None,
) -> int:
    """How many diagnostics Rust reports for the last of ``modules``, -1 where it declines it."""
    index = HelperIndex()
    for name, source in modules.items():
        index.add(name.removesuffix(".__init__"), ParsedSource(source, name))
    if registered:
        index = index.fork()
        for path, query, row, database in registered:
            index.register(path, query, row, database=database)
    name, source = list(modules.items())[-1]
    found = _core.module_diagnostics(
        source,
        version=sys.version_info[:2],
        dialect=dialect,
        schema_sql=SCHEMAS[dialect],
        rules=rules,
        import_style=None,
        untyped=False,
        module=name,
        index=index.rust(),
        name=name,
        variants=variants,
    )
    return -1 if found is None else len(found[0])


APP = HEAD + "{imports}\nclass Service:\n    def use(self, repo: Db):\n        {call}\n"
CASES = {
    "imported": ("from pkg.db import run", "run('SELECT nope FROM t', int)"),
    "module": ("from pkg import db", "db.run('SELECT id, name FROM t', int)"),
    "re-exported": ("from pkg import run", "run('SELECT nope FROM t', int)"),
    "renamed": ("import pkg", "pkg.go('SELECT nope FROM t', int)"),
    "method": ("from pkg import Db", "repo.one('SELECT id FROM t', str)"),
    "registered": ("import pkg", "pkg.db.plain('SELECT nope FROM t')"),
    "row": ("from .types import Row", "SQL[Row]('--sql\\nSELECT name AS id, id AS name FROM t')"),
    "relative": ("from . import db", "db.Db.st('SELECT id FROM t WHERE id = %s')"),
}
TREE = {
    "pkg.__init__": HEAD + INIT[0] + INIT[1] + INIT[4],
    "pkg.db": HEAD + DB[0] + DB[3] + DB[5],
    "pkg.types": HEAD + TYPES[0] + TYPES[2] + TYPES[5],
    "pkg.more": HEAD,
}


@pytest.mark.parametrize("case", CASES.values(), ids=CASES.keys())
def test_cases(case: tuple[str, str]) -> None:
    app = APP.format(imports=case[0], call=case[1])
    assert diagnosed({**TREE, "pkg.app": app}, [REGISTER[0]]) >= 1


REVIEWED = {
    "imported params": (
        {"a": "class P(TypedDict):\n    x: int\n"},
        "from a import P\nclass Local(TypedDict):\n    v: int\n"
        "q = SQL[Local, P]('--sql\\nSELECT %(x)s::int AS v')\n",
        0,
    ),
    "imported generic": (
        {"a": "class Row[T](TypedDict):\n    v: T\n"},
        "from a import Row\nclass Other[T]: ...\n"
        "q1 = SQL[Row]('--sql\\nSELECT 1 AS v')\nq2 = SQL[Row[str]]('--sql\\nSELECT 1 AS v')\n",
        0,
    ),
    "trailing indent": (
        {},
        'def run(q: "Annotated[str, SQL]\\n "): ...\nrun("SELECT nope FROM t")\n',
        0,
    ),
    "quoted any": (
        {},
        "def run[T](q: Annotated[str, SQL], t: type[T]) -> T: ...\n"
        "run(x + y, \"'Any'\")\nrun(x + y, 'Any\\n ')\nrun(x + y, 'Any')\n",
        2,
    ),
    "class name": (
        {},
        "class Db\u093e:\n    def run(self, q: Annotated[str, SQL]): ...\n"
        "def f(db: 'Db\u093e', ok: 'Db\u093e '):\n    db.run('SELECT nope FROM t')\n",
        0,
    ),
    "from on its own line": (
        {"a": "def run(q: Annotated[str, SQL]): ...\n"},
        "from a import run\ndef f():\n    x = (yield\n        from run('SELECT nope FROM t'))\n",
        1,
    ),
    "import line ending a string": (
        {"a": "def run(q: Annotated[str, SQL]): ...\n"},
        "from a import run\nx = '''\nimport ''' + str(run('SELECT nope FROM t'))\n",
        1,
    ),
    "import line with a comment ending a string": (
        {"a": "def run(q: Annotated[str, SQL]): ...\n"},
        "from a import run\nx = '''\nimport a # ''' + str(run('SELECT nope FROM t'))\n",
        1,
    ),
    "call after an import": (
        {"a": "def run(q: Annotated[str, SQL]): ...\n"},
        "from a import run\nimport a; run('SELECT nope FROM t')\n",
        1,
    ),
    "cyclic rows": (
        {
            "a": "from b import RB\nclass RA(RB):\n    x: int\nclass RA2(TypedDict):\n    z: int\n",
            "b": "from a import RA2\nclass RB(TypedDict):\n    y: int\nclass RB2(RA2):\n    w: int\n",
        },
        "from a import RA\nfrom b import RB2\n"
        "SQL[RA]('--sql\\nSELECT 1 AS x')\nSQL[RB2]('--sql\\nSELECT 1 AS w')\n",
        1,
    ),
    "cyclic re-exports": (
        {
            "a": "from b import run\n",
            "b": "from a import run\n",
            "c": "def run(q: Annotated[str, SQL]): ...\n",
        },
        "from a import run\nrun('SELECT nope FROM t')\n",
        0,
    ),
    "imported type a module lacks": (
        {"a": "x = 1\n"},
        "from a import Missing\nclass R(TypedDict):\n    v: Missing\nSQL[R]('--sql\\nSELECT 1 AS v')\n",
        0,
    ),
    "re-exported alias": (
        {
            "a": "Name = str\n",
            "b": "from a import Name\n",
            "c": "from b import Name\ndef run(q: Annotated[str, SQL], t: type[Name]) -> Name: ...\n",
        },
        "from c import run\nrun('SELECT 1 AS v', str)\n",
        1,
    ),
}


@pytest.mark.parametrize("case", REVIEWED.values(), ids=REVIEWED.keys())
def test_reviewed(case: tuple[dict[str, str], str, int]) -> None:
    modules, app, expected = case
    tree = {name: HEAD + source for name, source in modules.items()}
    rules = {"dynamic-query": "warn", "nullable-mismatch": "ignore"}
    assert diagnosed({**tree, "app": HEAD + app}, [], rules=rules) == expected


def test_registered_file_rust_does_not_read(tmp_path: Path) -> None:
    helper = "def run(sql, row=None, params=()): ...\n"
    for name, text in (("broken", "def run(:\n"), ("big", helper + "#" * 300_000)):
        first, second = tmp_path / name / "one", tmp_path / name / "two"
        first.mkdir(parents=True)
        second.mkdir()
        (first / "ext.py").write_text(text)
        (second / "ext.py").write_text(helper)
        index = HelperIndex()
        index.register("ext.run", "sql", "row", roots=[first, second])
        # The first root holding the file ends the search: the helper takes keywords only.
        positional, keywords, *_ = _core.index_helpers(index.rust())["ext"]["run"]
        assert (positional, keywords) == ([], ["row", "sql"])


def test_names_follow_a_module_added_later() -> None:
    index = HelperIndex()
    index.add("db", ParsedSource(HEAD + DB[1], "db"))
    app = ParsedSource("from alias import zap\nzap('SELECT nope FROM t')\n", "app")
    settings = Settings(schema_sql=SCHEMAS["postgres"], helpers=index)
    assert check_source(app, settings) == []
    index.add("alias", ParsedSource("from db import run as zap\n", "alias"))
    assert [d["rule"] for d in check_source(app, settings)] == ["unknown-column"]


def test_one_index_on_two_threads() -> None:
    """Modules importing each other's row types are read whole by the thread that is first."""
    modules, _, _ = REVIEWED["cyclic rows"]
    pad = "".join(f"class Pad{i}(TypedDict):\n    v{i}: int\n" for i in range(200))
    apps = [
        HEAD + "from a import RA\nSQL[RA]('--sql\\nSELECT 1 AS x')\n",
        HEAD + "from b import RB2\nSQL[RB2]('--sql\\nSELECT 1 AS w')\n",
    ]
    settings = {"version": sys.version_info[:2], "schema_sql": SCHEMAS["postgres"]}

    def check(index: object, app: str) -> int:
        found = _core.module_diagnostics(app, index=index, name="app", module="app", **settings)
        assert found is not None
        return len(found[0])

    for _ in range(20):
        index = HelperIndex()
        for name, source in modules.items():
            index.add(name, ParsedSource(HEAD + source + pad, name))
        rust = index.rust()
        with ThreadPoolExecutor(2) as pool:
            raced = list(pool.map(lambda app, rust=rust: check(rust, app), apps))
        assert sum(raced) == 1
        assert [check(rust, app) for app in apps] == raced


def test_index_in_a_forked_child() -> None:
    """A child forked after an index was built, as by ``sqlty breaking``, builds one too."""
    script = (
        "import os, sys\n"
        "from sqlty._core import module_index\n"
        "steps = [('add', f'm{i}', 'x = 1\\n', f'm{i}', [], None) for i in range(50)]\n"
        "module_index(sys.version_info[:2], steps)\n"
        "if (pid := os.fork()) == 0:\n"
        "    module_index(sys.version_info[:2], steps)\n"
        "    sys.exit(0)\n"
        "sys.exit(os.waitstatus_to_exitcode(os.waitpid(pid, 0)[1]))\n"
    )
    done = subprocess.run(
        [sys.executable, "-W", "ignore::DeprecationWarning", "-c", script], timeout=60, check=False
    )
    assert done.returncode == 0
