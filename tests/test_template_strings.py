from __future__ import annotations

import re

import pytest

from sqlty import SQLTemplate
from sqlty._core import template_strings
from sqlty.core import HelperIndex, ParsedSource, Settings, check_source, fix_source, rewrite_source

MARKER = re.compile(r"\s*--\s?sql(?:\s|$)")


def marked(text: str) -> list[tuple[str, list[str | None]]]:
    return [
        (query, list(params))
        for _, _, query, params in template_strings(text) or []
        if query is not None and MARKER.match(query)
    ]


CASES = {
    "fields and specs": (
        'def f(n: int, s: str):\n    q = t"--sql\\nSELECT {n}, {s:b}, {1.5:t}, {x:s}, 5%"\n',
        [("--sql\nSELECT %s, %s, %s, %s, 5%%", ["int", "str", "float", None])],
    ),
    "debug text is part of the query": (
        'q = t"--sql\\nSELECT {n=:s}"\n',
        [("--sql\nSELECT n=%s", [None])],
    ),
    "debug text without a spec converts": ('q = t"--sql\\nSELECT {n=}"\n', []),
    "conversion": ('q = t"--sql\\nSELECT {n!r}"\n', []),
    "nested spec": ('q = t"--sql\\nSELECT {n:{w}}"\n', []),
    "empty spec": ('q = t"--sql\\nSELECT {n:}"\n', []),
    "concatenated": (
        'q = (t"--sql\\nSELECT {1}"\n     t" AND {2}")\n',
        [("--sql\nSELECT %s AND %s", ["int", "int"])],
    ),
    "unmarked": ('q = t"SELECT {1}"\nr = "--sql"\n', []),
    "nested in a field": ("q = t\"{t'--sql\\nSELECT {1}'}\"\n", [("--sql\nSELECT %s", ["int"])]),
    "triple-quoted": ('q = t"""--sql\nSELECT {1}\n"""\n', [("--sql\nSELECT %s\n", ["int"])]),
    "unparsable": ('q = t"--sql\nSELECT {1}"\ndef (\n', []),
}


@pytest.mark.parametrize(("text", "expected"), CASES.values(), ids=CASES.keys())
def test_cases(text: str, expected: list[tuple[str, list[str | None]]]) -> None:
    for newline in ("\n", "\r\n", "\r"):
        assert marked(text.replace("\n", newline)) == expected


def test_repr_shows_the_template() -> None:
    user_id = 1
    query = SQLTemplate[tuple[int]](t"--sql\nSELECT {user_id}")
    assert repr(query) == f"SQLTemplate({query.template!r})"


def test_rewrite_source_types_a_field_by_a_relative_import():
    index = HelperIndex()
    index.add("pkg.ids", 'from typing import NewType\nUserId = NewType("UserId", int)\n')
    settings = Settings(helpers=index)
    source = ParsedSource(
        "from .ids import UserId\n"
        "def f(user: UserId):\n"
        '    return t"--sql\\nSELECT {user}::int AS n"\n',
        "pkg.app",
    )
    rewritten = rewrite_source(source, settings)
    assert "SQLTemplate[tuple[int]](" in rewritten
    assert rewritten == fix_source(source, settings)
    assert check_source(ParsedSource(rewritten, "pkg.app"), settings) == []
