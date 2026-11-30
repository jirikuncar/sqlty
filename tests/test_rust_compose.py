"""``psycopg.sql`` compositions rendered in Rust (``sqlty_python::compose``) and by psycopg.

Each ``run(...)`` argument is also evaluated with the real ``psycopg.sql`` classes against
the module constants; where both render, the SQL must match. Rust renders every
``sql.Literal(...)`` as ``NULL``, so those are left out. ``rust/fuzz`` (``compose``)
generates more.
"""

from __future__ import annotations

import ast
import functools
import sys

import pytest
from psycopg import sql

from sqlty._core import rendered_compositions

HEAD = """\
import psycopg
from psycopg import sql
from psycopg import sql as s, pq
from psycopg.sql import SQL, Identifier as Ident, Literal, Placeholder, Composed
TABLE = "users"
PARTS = [sql.Identifier("a"), sql.Identifier("b")]
COLS = sql.SQL(", ").join(PARTS)
TWICE = "x"
TWICE = "y"
names = ["a"]
names.append("b")
"""


def psycopg(expression: str, scope: dict[str, object]) -> object:
    """``expression`` rendered by psycopg, or the reason it is not."""
    try:
        return eval(expression, dict(scope)).as_string(None)  # noqa: S307
    except Exception as error:  # noqa: BLE001
        return type(error)


@functools.cache
def constants() -> dict[str, object]:
    scope: dict[str, object] = {}
    exec(HEAD, scope)  # noqa: S102
    return scope


def same(source: str, **scope: object) -> int:
    """How many compositions Rust renders as psycopg does; raises where they differ."""
    rust = rendered_compositions(source, sys.version_info[:2])
    assert rust is not None
    data = source.encode()
    runs = sorted(
        (len(source[: offset(source, arg)].encode()), ast.get_source_segment(source, arg) or "")
        for node in ast.walk(ast.parse(source))
        if isinstance(node, ast.Call)
        and isinstance(node.func, ast.Name)
        and node.func.id == "run"
        and (arg := node.args[0] if node.args else None) is not None
    )
    rendered = {at: text for at, read, text in rust if read and text not in (None, "unchecked")}
    checked = 0
    for at, expression in runs:
        assert data[at:].startswith(expression.encode())
        expected = psycopg(expression, {**constants(), **scope})
        if at in rendered and isinstance(expected, str) and "Literal" not in expression:
            assert rendered[at] == expected, expression
            checked += 1
    return checked


def offset(source: str, node: ast.expr) -> int:
    lines = source.splitlines(keepends=True)
    return sum(map(len, lines[: node.lineno - 1])) + len(
        lines[node.lineno - 1].encode()[: node.col_offset].decode()
    )


CASES = {
    "format": "sql.SQL('SELECT {} FROM {t}').format(sql.Identifier('a', 'b'), t=Ident(TABLE))",
    "join": "sql.SQL(', ').join([sql.Identifier('a'), sql.Placeholder('b'), 1, 'x', None])",
    "add": "sql.SQL('SELECT ') + COLS + sql.SQL(' FROM ') + sql.Identifier(TABLE)",
    "literal": "sql.SQL('WHERE a = {}').format(sql.Literal(unknown))",
    "escapes": "sql.SQL('{{}} {}').format('it''s a\\\\b')",
    "composed": "sql.Composed(['a', sql.SQL('b'), True])",
    "placeholder": "SQL('{} {}').format(Placeholder(), Placeholder('n', 't'))",
    "name": "sql.SQL('SELECT 1 FROM ') + local",
    "text": "sql.SQL('{}'.format('a') + ', '.join(['b', 'c']))",
}


@pytest.mark.parametrize("expression", CASES.values(), ids=CASES.keys())
def test_cases(expression: str) -> None:
    source = HEAD + f"def build(param):\n    local = sql.SQL('t')\n    run({expression})\n"
    assert same(source, local=sql.SQL("t")) == (expression != CASES["literal"])
    assert rendered_compositions(source, sys.version_info[:2])[0][2] not in (None, "unchecked")


# Expressions psycopg renders or rejects that the generated ones reach only by chance.
EDGES = [
    "sql.SQL('{}').format(-1)",
    "sql.SQL(', ').join(['a\\x00'])",
    "sql.SQL(', ').join(['a\\\\b'])",
    "sql.SQL(', ').join('ab')",
    "sql.SQL(1)",
    "sql.Placeholder('a', 1)",
    "pg.sql.SQL('a') + psycopg.connect('a')",
    " + ".join(["sql.SQL('a')"] * 70),
    "sql.Composed([sql.SQL('a'), ...])",
    "sql.Composed([sql.SQL('a'), 2j])",
    "sql.SQL(', ').join(b'x')",
    "sql.SQL(', ').join([sql.SQL('a')] + [sql.SQL('b')])",
    "sql.SQL(', ').join([b'a' + b'b'])",
    "sql.SQL(', ').join([1 + 2])",
    "sql.SQL('{a!')",
    "sql.SQL('{a!').format(a=1)",
    "sql.SQL('{a!r').format(a=1)",
    "sql.SQL('{a!rx}').format(a=1)",
    "sql.SQL('{a!r:>3}').format(a=1)",
    "sql.SQL('{a:{b}}').format(a=1, b=2)",
    "sql.SQL('{a:').format(a=1)",
    "sql.SQL('{a').format(a=1)",
    "sql.SQL('{a{').format(a=1)",
    "sql.SQL('a', 'b')",
    "sql.SQL()",
    "sql.SQL(obj='a', seq='b')",
    "sql.Placeholder('a)')",
    "sql.Placeholder('a', 'x')",
    "sql.Placeholder(1)",
    "sql.Identifier()",
    "sql.Identifier('a', name='b')",
    "sql.SQL('{\u0661}').format(1)",
    "sql.SQL('{1}').format(sql.SQL('a'))",
    "sql.SQL('{}{0}').format(sql.SQL('a'))",
    "sql.SQL('{0}{}').format(sql.SQL('a'))",
    "sql.SQL('{99999999999999999999999}').format(sql.SQL('a'))",
    "sql.SQL('{0}{}'.format('a', 'b'))",
    "sql.SQL('{}{0}'.format('a', 'b'))",
    "sql.SQL('{\u0661}'.format('a'))",
    "sql.SQL('{a.b}'.format(a='x'))",
    "sql.SQL('{a[0]}'.format(a='x'))",
    "sql.SQL('{a!r}'.format(a='x'))",
    "sql.SQL('{a:>3}'.format(a='x'))",
    "sql.SQL('{{}} {}'.format('a'))",
    "sql.SQL('{} {} {} {} {}'.format(None, True, False, 1, 1.5))",
    "sql.SQL('{}'.format(1e999))",
    "sql.Placeholder('a', 's') + sql.Placeholder('a', 'b')",
    "sql.SQL('{}'.format(b'x'))",
    "sql.SQL('{}'.format())",
    "sql.SQL('{x}'.format(y=1))",
    "sql.SQL(', '.join(iterable=['a']))",
    "sql.SQL(', '.join(['a'], ['b']))",
    "sql.SQL(', '.join(sql.Composed([sql.SQL('a')])))",
    "sql.SQL(', '.join(sql.Composed([])))",
    "sql.SQL(', '.join([1]))",
    "sql.SQL(', '.join(None))",
    "sql.SQL(''.format())",
    "sql.SQL('a'.strip())",
    "sql.SQL(1 .format())",
    "sql.SQL(TABLE[0])",
    "sql.SQL(sql.SQL('a') + 'b')",
    "sql.SQL('{}').format(*PARTS)",
    "sql.SQL('{a}').format(**{'a': 1})",
    "sql.Composed([*PARTS])",
    "sql.Composed((sql.SQL('a'), Ellipsis, 2j))",
    "sql.SQL(', ').join(sql.Composed(PARTS))",
    "sql.SQL(', ').join(sql.SQL('ab'))",
    "sql.SQL(', ').join(Ident('a'))",
    "sql.SQL('{}').format(sql.SQL('a') + sql.Identifier('b') + sql.SQL('c'))",
    "sql.SQL('{}').format(sql.Identifier('a') + 'b')",
    "Ident('a') + Ident('b')",
    "pq.Format.TEXT",
    "psycopg.sql.Other('a')",
    "sql.SQL(ANNOTATED)",
    "sql.SQL(AUGMENTED)",
    "sql.SQL(CHAINED)",
    "sql.SQL(Klass)",
    "sql.SQL(os)",
    "sql.SQL(path)",
    "sql.SQL(decorated)",
    "sql.SQL(bare)",
    "sql.SQL(slots)",
]
EDGE_HEAD = """\
import os.path
import psycopg as pg
from os import path as path, sep
ANNOTATED: str = "a"
bare: int
AUGMENTED = "a"
AUGMENTED += "b"
CHAINED = OTHER = CHAINED = "a"
class Klass: ...
slots = {}
slots["a"] = 1
slots.attr[0] = 1
slots.attr.append(1)
slots.copy()
@decorator
async def decorated(param): ...
@decorator
def plain(param): ...
"""


@pytest.mark.parametrize("expression", EDGES)
def test_edges(expression: str) -> None:
    same(HEAD + EDGE_HEAD + f"def build(param):\n    local: str = 'x'\n    run({expression})\n")


def test_a_composition_reads_an_aliased_module_and_starred_arguments() -> None:
    source = 'import psycopg.sql as s\nrun(s.SQL("SELECT 1"))\nrun(s.SQL(*parts))\n'
    rendered = rendered_compositions(source, sys.version_info[:2])
    assert [text for _, _, text in rendered or []] == ["SELECT 1", "unchecked"]


def test_a_composition_needs_no_psycopg(monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setitem(sys.modules, "psycopg", None)
    source = 'from psycopg import sql\nrun(sql.SQL("SELECT 1"))\n'
    assert rendered_compositions(source, sys.version_info[:2]) == [(28, True, "SELECT 1")]
