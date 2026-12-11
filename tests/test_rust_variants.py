from __future__ import annotations

import sys

import pytest

from sqlty._core import call_variants

HEAD = """\
import psycopg
from psycopg import sql
from typing import Literal
from sqlty import SQL
import sqlty
TABLE = "users"
ORDER = {"new": "created DESC", "old": "created", TABLE: "id"}
COLS = sql.SQL(", ").join([sql.Identifier("a"), sql.Identifier("b")])
BASE = "SELECT id FROM " + TABLE
TWICE = "x"
TWICE = "y"
def where(kind: Literal["a", "b"], extra="") -> str:
    if kind == "a":
        return " WHERE a" + extra
    return " WHERE b"
def pick(flag, yes=" yes", *, no=" no"):
    return yes if flag else no
def loop(n):
    for _ in n:
        return "x"
    return "y"
def deep(k: Literal["p", "q"]):
    match k:
        case "p":
            return where("a", k)
        case _:
            return pick(k, no=k)
@decorated
def wrapped():
    return "w"
"""
SIGNATURES = [
    "def build(flag: bool, kind: Literal['a', 'b'], mode: 'Literal[\"new\", \"old\"]', other=None):",
    "async def build(flag, kind: Literal['a'], /, mode: Literal['a', 1] = 'a', *x, **y):",
    "def build(kind: typing.Literal['a', 'b', 'a'], *, mode: Literal['new'], flag=lambda q: q):",
]


def rows(source: str, start: int, limit: int = 64) -> list[tuple[bool, list[str] | None]]:
    found = call_variants(source, sys.version_info[:2], limit)
    assert found is not None
    return [
        (read, None if variants is None else sorted(text for text, _, _ in variants))
        for at, read, variants, *_ in found
        if at >= start
    ]


CASES = {
    "conditional": "    cond = ' a' if flag else ' b'\n    run(BASE + cond)\n",
    "branches": "    q = BASE\n    if flag:\n        q += ' x'\n    elif mode:\n        q += ' y'\n"
    "    run(q)\n",
    "literal": "    run(BASE + ORDER[mode] + where(kind))\n",
    "match": "    match kind:\n        case 'a':\n            q = ' one'\n        case _:\n"
    "            q = ' rest'\n    run(BASE + q)\n",
    "returns": "    if flag:\n        return\n    q = deep(kind)\n    run(q)\n",
    "declared": "    q = SQL[int, tuple[int]]('SELECT %s') if flag else SQL[int]('SELECT 1')\n"
    "    run(q)\n",
    "composed": "    q = sql.SQL('SELECT {} FROM {}').format(COLS, sql.Identifier(kind))\n    run(q)\n",
    "dynamic": "    q = sql.SQL('SELECT {}').format(sql.Identifier(other))\n    run(q)\n",
    "loop": "    q = BASE\n    for x in items:\n        q += ' x'\n    run(q)\n",
    "inside": "    q = BASE\n    try:\n        if flag:\n            q += ' f'\n        run(q)\n"
    "    finally:\n        pass\n",
    "composed unbound": "    if flag:\n        x = ' a'\n    run(sql.SQL(x))\n    run(BASE)\n",
    "starred": "    run(pick(*TABLE))\n    run(loop(TABLE))\n    run(BASE)\n",
    "unpassed": "    run(deep())\n    run(pick())\n    run(BASE)\n",
    "patterns": "    match kind:\n        case 'a' | 1:\n            q = ' one'\n        case _:\n"
    "            q = ' rest'\n    run(BASE + q)\n    run(BASE)\n",
    "annotations": "    run(odd(kind, mode))\n    run(BASE)\n"
    "def odd(k: 'Literal[', j: f().Literal['a']):\n    return k + j\n",
    "values": "    c = sql.Composed([None, True, 1, 1.5, b'x', ..., [1], sql.Identifier('t'),"
    " sql.Placeholder('p'), sql.SQL('s')])\n    d = {'k': c, 'j': 'x'}\n"
    "    if flag:\n        q = ' a'\n    else:\n        q = ' a'\n"
    "    run(sql.SQL('{}{}').format(d['k'], sql.SQL(q)))\n    run(BASE)\n",
    "dict": "    d = {'a': ' x', 'a': ' y'}\n    run(sql.SQL(', ').join(d))\n    run(d)\n"
    "    e = {'a': ' x' if flag else ' y'}\n    run(BASE + e['a'] + TABLE[0] + str(' x'))\n"
    "    q = SQL[int]('SELECT 1')\n    run(q.format())\n    run(SQL('SELECT 1'))\n"
    "    run(BASE + ANNOTATED + CHAINED + AUG + slots)\n"
    "ANNOTATED: str = ' a'\nCHAINED = OTHER = CHAINED = ' b'\nclass Klass: ...\n"
    "slots = {}\nslots['a'] = 1\nKlass.attr: int = 1\nAUG = ' a'\nAUG += ' b'\n"
    "import os.path, os\nfrom os import path, path\nslots.attr += 1\n",
    "statements": "    global G\n    d = {'k': ' x'}\n    d['k'].x.append(1)\n    f().append(1)\n"
    "    (await g()).append(1)\n    a, b = [' x', ' y']\n    [c, e] = (' x', ' y')\n"
    "    [h, i] = [' x', ' y']\n    j, d['j'] = ' x', ' y'\n    k, l = ' x', ' y', ' z'\n"
    "    m = n = ' m'\n    if (await flag):\n        q = ' a'\n    else:\n        q = ' b'\n"
    "    match kind:\n        case {'a': 1, **rest}:\n            q = ' r'\n"
    "        case [*others]:\n            q = ' o'\n        case _:\n            pass\n"
    "    def inner(z=lambda: 0):\n        nonlocal flag\n        flag = 1\n"
    "    run(BASE + a + c + h + j + q + m + n)\n    run(sql.SQL('{}'.format(b'x')))\n"
    "    run(BASE)\n",
    "flow": "    x: int\n    d = {'k': ' x'}\n    d.attr: str = ' a'\n    q = ' a'\n    q *= 2\n"
    "    d.x += ' a'\n    if flag:\n        q = ' a'\n    else:\n        raise ValueError\n"
    "    match other:\n        case 'a' | 'b':\n            q = ' b'\n    with lock:\n        pass\n"
    "    try:\n        pass\n    except E:\n        pass\n    except:\n        pass\n"
    "    await d.append(1)\n    print(1)\n    (a or b).append(1)\n"
    "    if flag(lambda: 0):\n        q = ' c'\n    run(BASE + q)\n    run(BASE + TABLE[0])\n"
    "    u = sql.SQL('{}'.format(b'x'))\n    run(u)\n    run(where(sql.SQL('{}'.format(b'x'))))\n"
    "    run(sql.Composed(['a\\x00']))\n    run(pick(**kw))\n    run(deep(other))\n"
    "    run(BASE + noret(flag) + twice() + wrapped() + lit('a', 'b'))\n"
    "    run(DEEP)\n    run(BASE)\n"
    "def noret(k):\n    if k:\n        return ' a'\n"
    "def twice():\n    return ' a'\ndef twice():\n    return ' b'\n"
    "def lit(k: Literal['a', 1], j: list['a'], z=lambda: 0):\n    return ' l'\n"
    "class Holder:\n    def method(self, flag):\n        run(BASE + (' a' if flag else ' b'))\n"
    "DEEP = " + "(" * 70 + "' a'" + " + ' b')" * 70 + "\n",
    "more": "    if flag:\n        q = ' a'\n    elif mode:\n        q = ' b'\n    else:\n        q = ' c'\n"
    "    flag = other\n    flag\n    run(BASE + q)\n    d = {'a': ' x'}\n    run(BASE + d['z'])\n"
    "    run(BASE + twice())\n    run(BASE + wrapped())\n    run(BASE + lit())\n"
    "    run(where(sql.SQL('{}'.format(b'x'))))\n    u = sql.SQL('{}'.format(b'x'))\n"
    "    match u:\n        case 'a':\n            run(BASE)\n    match u:\n        case 'a':\n"
    "            pass\n    run(BASE + q)\n    if flag:\n        z = sql.SQL('{}'.format(b'x'))\n"
    "        run(BASE + z)\n    def inner(z=lambda: 0, y=lambda w: w):\n"
    "        run(BASE + (' a' if flag else ' b'))\n    run(BASE)\n"
    "def twice():\n    return ' a'\ndef twice():\n    return ' b'\n"
    "def lit(k: Literal['a', 1], j: list['a']):\n    return k + j\n",
    "unread": "    match U:\n        case 'a':\n            run(BASE)\n    run(pick(U))\n"
    "    run(BASE + other())\n    run(BASE + lit2())\n    if flag:\n        z = U\n        run(BASE + z)\n"
    "    match other:\n        case 'a':\n            q = ' a'\n        case _:\n            q = ' b'\n"
    "    run(BASE + q)\n    match U:\n        case 'a':\n            pass\n    run(BASE)\n"
    "U = sql.SQL('{}'.format(b'x'))\ndef lit2(k: Literal['a', 1]):\n    return k\n"
    "def outer(z=lambda: 0):\n    def inner():\n        run(BASE + (' a' if flag else ' b'))\n",
    "nonlocal": "    nonlocal other\n    if flag:\n        other = ' a'\n    run(BASE + other)\n",
    "default": "    @run(BASE)\n    def inner(q=run(BASE)) -> run(BASE):\n        pass\n    run(BASE)\n",
    "loops": "    import os.path\n    class K: ...\n    while flag:\n        run(BASE + (' a' if mode else ' b'))\n"
    "    run(BASE + lit3(kind, other))\n"
    "    if mode:\n        r = ' a' if flag else ' a'\n        run(BASE + r + pick(mode))\n    run(BASE)\n"
    "def lit3(k: Literal['a', 'b'], j: Literal['x']):\n    return ' ' + k + j\n"
    "def outer(z=lambda w: w):\n    def inner():\n        run(BASE + (' a' if flag else ' b'))\n",
}


# fmt: off
EXPECTED = {
    "conditional": [(True, ["SELECT id FROM users a", "SELECT id FROM users b"])],
    "branches": [(True, ["SELECT id FROM users", "SELECT id FROM users x", "SELECT id FROM users y"])],
    "literal": [
        (True, ["SELECT id FROM userscreated DESC WHERE a", "SELECT id FROM userscreated DESC WHERE b", "SELECT id FROM userscreated WHERE a", "SELECT id FROM userscreated WHERE b"]),
        (True, ["a", "b"]),
    ],
    "match": [(True, ["SELECT id FROM users one", "SELECT id FROM users rest"])],
    "returns": [(True, ["a", "b"]), (True, [" yes", "a", "b"])],
    "declared": [(True, ["SELECT %s", "SELECT 1"])],
    "composed": [(True, ['SELECT "a", "b" FROM "a"', 'SELECT "a", "b" FROM "b"'])],
    "dynamic": [(True, None)],
    "loop": [(True, None)],
    "inside": [(True, None)],
    "composed unbound": [(True, None), (True, ["SELECT id FROM users"])],
    "starred": [(True, None), (True, None), (True, None), (True, ["users"]), (True, ["SELECT id FROM users"])],
    "unpassed": [(True, [" WHERE ap", " WHERE b", " yes", "q"]), (True, None), (True, ["SELECT id FROM users"])],
    "patterns": [(True, ["SELECT id FROM users one", "SELECT id FROM users rest"]), (True, ["SELECT id FROM users"])],
    "annotations": [(True, ["anew", "aold", "bnew", "bold"]), (True, ["a", "b"]), (True, ["SELECT id FROM users"])],
    "values": [(True, None), (True, ["SELECT id FROM users"])],
    "statements": [
        (True, ["SELECT id FROM users x x x x a m m", "SELECT id FROM users x x x x b m m", "SELECT id FROM users x x x x o m m", "SELECT id FROM users x x x x r m m"]),
        (False, None),
        (True, ["SELECT id FROM users"]),
    ],
    "nonlocal": [(True, None)],
    "default": [(True, None), (True, None), (True, None), (True, ["SELECT id FROM users"])],
}
COUNTS = {"dict": (8, 5), "flow": (17, 5), "more": (12, 5), "unread": (9, 3), "loops": (7, 7)}
# fmt: on


@pytest.mark.parametrize("name", EXPECTED)
def test_calls_read_their_variants(name: str) -> None:
    prefix = HEAD + SIGNATURES[0] + "\n"

    assert rows(prefix + CASES[name], len(prefix)) == EXPECTED[name]


@pytest.mark.parametrize("name", COUNTS)
def test_a_dense_module_reads_the_calls_it_can_resolve(name: str) -> None:
    prefix = HEAD + SIGNATURES[0] + "\n"

    found = rows(prefix + CASES[name], len(prefix))

    assert (len(found), sum(variants is not None for _, variants in found)) == COUNTS[name]


def test_a_module_without_psycopg() -> None:
    source = "from sqlty import SQL\ndef build(flag):\n    run(other(flag))\n    run('SELECT 1')\n"

    assert rows(source, 0) == [(True, None), (True, None), (True, ["SELECT 1"])]


def test_more_variants_than_the_limit_are_not_read() -> None:
    flags = "".join(f"    q += ' a{i}' if f{i} else ' b{i}'\n" for i in range(13))
    source = HEAD + "def build(**f):\n    q = BASE\n" + flags + "    run(q)\n"
    prefix = HEAD + SIGNATURES[0] + "\n"

    assert rows(source, len(HEAD)) == [(True, None)]
    assert rows(prefix + CASES["literal"], len(prefix), limit=3) == [
        (True, None),
        (True, ["a", "b"]),
    ]
    assert len(rows(prefix + CASES["literal"], len(prefix))[0][1] or []) == 4
