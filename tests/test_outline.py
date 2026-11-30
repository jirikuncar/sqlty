"""Rust reads every Python syntax: a file it declines has no row types.

The row types it reads are frozen in ``tests/mdtest/types/``.
"""

from __future__ import annotations

import sys

import pytest

from sqlty._core import type_definitions

VERSION = sys.version_info[:2]

CASES = {
    "f-strings": 'x = f"{a!r}" f"{ b = !s:>10}" f"{c:{d}.{e}f}" f\'{"q"}\' rf"\\d{x}" F"{{}}{x}{{"\n',
    "multiline f-string with a comment": 'x = f"""\n{a\n # c\n}\n"""\n',
    "f-string specs and debug text": 'x = f"{x:=10}" f"{(x:=10)}" f"{x!r:}" f"{x=:}" f"{x=!a}"\n',
    "nested specs": 'x = f"{x:{y:{z}}}"\n',
    "f-strings merged with plain and u strings": (
        'x = f"{\'a\' if b else \'c\'}" f"{x!r}" "plain" f"{y}" u"z"\n'
        'x = u"a" f"{b}"\ny = f"{b}" u"a"\nz = f""\nw = f"" ""\n'
    ),
    "t-strings": (
        't = t"{x!r:>{w}} {y=} {z:{a}}"\nu = t"a" t"b{c}" t"""\n{d}\n"""\n'
        'x = t"{ x  !r }"\nz = t"{ (x) }"\n'
    ),
    "escapes": 'x = "\\N{BULLET}" "\\777" r"\\N" u"\\u00e9"\ny = b"\\x00\\777" rb"\\x" Br"c"\n',
    "continuation lines": 'x = "a" \\\n    "b"\ny = """\\\nab"""\n',
    "crlf": 'x = """a\r\nb"""\r\nclass A:\r\n    y: int = 1\r\n',
    "lone cr": 'x = 1\ry = "a\\\r"\rclass A:\r    y: int\r',
    "form feed and tabs": "x = 1\x0c\nif x:\n\tclass A:\n\t\ty: int\n",
    "non-ascii columns": 'ž = "é"; ñ = f"{ž}é{ñ!r}"\nclass Ž:\n    é: "ñ" = "ü"\n',
    "decorators with comments": "@ d . e ( 1 )\n# c\n\n@(f)\nasync  def g(): pass\n@d\nclass A: pass\n",
    "parenthesized bases and annotations": (
        "class A(\n  B,\n  ):\n  x: (\n    int\n  ) = (1)\n"
        'def f(a: "int" = 1, *args: int, b: (\n    str\n) = "", **kw: (int)): pass\n'
    ),
    "parameters": "def f(*, a): ...\ndef g(a, /): ...\ndef h(*a: *Ts): ...\nlambda a, b=1, *c, d, e=2, **f: 0\n",
    "type parameters": "type X[T] = list[T]\ndef f[T: (int, str), *Ts = *tuple[int], **P = [int]](): pass\n",
    "calls and generators": "f(a)(b)[c].d\nf(*a, **b, c=1)\nf(x for x in y if z)\nf((x for x in y))\n",
    "slices": "a[1:2, ::3, ...]\na[:]\na[1:]\na[b:=1]\na[*b]\n",
    "operators": "x = not a and b or c if d else e\nx = -~+a ** -b\nx = a < b <= c is not d not in e\n",
    "displays": 'x = [*a, *b]\n{**a, "b": 1}\n{1, 2}\n()\n(a,)\na, *b = c\n[a, b] = c\n',
    "comprehensions": (
        "x = [i for i in range(3) for j in range(i) if i if j]\nx = {k: v for k, v in d}\n"
    ),
    "numbers": "x = 0b1_0 + 0o7 + 0xFF + 1_000 + 1e-3 + 1J + 00 + 9999999999999999999999 + .5 + 5.\n",
    "annotated assignments": "x: int\nx.y: int = 1\n(x): int = 1\nx[0]: int\n",
    "imports": "import a.b.c as d, e\nfrom ... import x\nfrom .a import (b as c, d)\nfrom a import *\n",
    "match": (
        "match x:\n    case {1: a, **r}: pass\n    case [a, *_]: pass\n    case P(a, b=c) if d: pass\n"
        '    case -1 | 1+2j | "s" | b"b" | a.b: pass\n    case (a as b): pass\n    case True: pass\n'
    ),
    "try": "try:\n    pass\nexcept A, B:\n    pass\nfinally:\n    pass\n",
    "try star": "try:\n    pass\nexcept* C:\n    pass\n",
    "with": "with (a as b, c as d,):\n    pass\nwith (a, b):\n    pass\n",
    "function bodies are cut to the classes they hold": (
        "def f():\n    x = 1\n    if a:\n        pass\n    elif b:\n        class C: pass\n    else:\n"
        "        x = 1\n    for i in x:\n        try:\n            class D: pass\n        except E:\n"
        "            pass\n    match x:\n        case 1:\n            class F: pass\n        case _:\n"
        "            pass\n"
        "class A:\n    def f(self):\n        x = 1\n        class B: pass\n    async def g(self): return 1\n"
    ),
    "statements a file may hold": (
        "del a, b[0], c.d\nglobal a, b\nassert x, y\nraise A from B\nreturn\nyield 1\nawait x\n"
        "while x:\n    pass\nelse:\n    pass\nasync def f():\n    async with a as b: pass\n"
        "    async for x in y: pass\n    [x async for x in y]\n"
    ),
    "every operator, import and kept statement": (
        "import a.b as c, d\nfrom .e import f as g, h\nfrom . import i\n"
        "x = a - b >> c ^ d | e & f // g % h @ i ** j << k\n"
        "y = a != b > c is d in e not in f is not g <= h >= i < j == k\n"
        "for x in y:\n    break\nelse:\n    continue\n"
        "if a:\n    pass\nelif b:\n    pass\nelif c:\n    pass\nelse:\n    pass\n"
        "def f(a, /, b=1, *c, d=2, e, **g): ...\nlambda a, /, b=1, *c, d=2, **e: 0\n"
        "match x:\n    case None | False | True: pass\n"
        "x += 1\nx *= 2\nx /= 3\nnonlocal x\n"
        "def g():\n    if a:\n        class E: pass\n    elif b:\n        pass\n"
        "async def f():\n    async for x in y:\n        class C: pass\n"
        "    async with a as b, c:\n        class D: pass\n"
    ),
    "lazy imports": "lazy import f\nlazy from a import b\n",
    "unpacking in comprehensions": "x = {**d for d in ds}\nx = [*a for a in b]\n",
}


@pytest.mark.parametrize("text", CASES.values(), ids=CASES.keys())
def test_cases(text: str) -> None:
    assert type_definitions(text, "m", VERSION) is not None


DECLINED = {
    "not valid Python": "this is not valid python {{{\n",
    "surrogate escape": 'from typing import TypedDict\nx = "\\ud800"\nclass A(TypedDict):\n    a: int\n',
    "longer than 256 KiB": "from typing import TypedDict\nclass A(TypedDict):\n    a: int\n"
    + "x = 1\n" * 50_000,
    "nested too deep": "from typing import TypedDict\nx = "
    + "-" * 1001
    + "1\nclass A(TypedDict):\n    a: int\n",
}


@pytest.mark.parametrize("text", DECLINED.values(), ids=DECLINED.keys())
def test_declined_files_have_no_types(text: str) -> None:
    """A file that does not parse, or that Rust declines where ``ast`` reads it, has no
    types: there is no fallback."""
    assert type_definitions(text, "m", VERSION) is None


@pytest.mark.parametrize("newline", ["\r\n", "\r"])
def test_newlines_read_as_line_feeds(newline: str) -> None:
    text = (
        "from typing import Literal, TypedDict\nclass Row(TypedDict):\n    a: int\n"
        "    b: Literal['x']\nif c:\n\tclass Tab(TypedDict):\n\t\ta: str\n"
    )
    found = type_definitions(text, "m", VERSION)
    assert found is not None and len(found) == 2
    assert type_definitions(text.replace("\n", newline), "m", VERSION) == found
