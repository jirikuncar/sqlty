"""``ast.unparse`` written in Rust (``sqlty_python::unparse``) against the one of Python.

Expressions of the package and fixed spellings must unparse alike; ``rust/fuzz``
(``unparse``) generates more.
"""

from __future__ import annotations

import ast
import pathlib
import warnings

import pytest

from sqlty._core import unparse_expression

ROOT = pathlib.Path(__file__).resolve().parent.parent


def test_expressions_of_the_package() -> None:
    """Every expression of sqlty's own source and scripts, as written and as unparsed."""
    checked = 0
    for path in sorted(
        path
        for folder in ("src/sqlty", "scripts", "benchmarks")
        for path in (ROOT / folder).rglob("*.py")
    ):
        if path.name == "_stdlib.py":
            continue
        text = path.read_text()
        lines = text.encode().splitlines(keepends=True)
        for node in ast.walk(ast.parse(text)):
            if isinstance(node, ast.expr) and not isinstance(node, (ast.Slice, ast.Starred)):
                expected = ast.unparse(node)
                written = segment(lines, node)
                for source in (f"({written}\n)", expected):
                    try:  # the text of an f-string is not an expression
                        with warnings.catch_warnings():  # a regex unparsed out of its raw string
                            warnings.simplefilter("ignore", SyntaxWarning)
                            tree = ast.parse(source, mode="eval")
                        if ast.unparse(tree.body) != expected:
                            continue
                    except SyntaxError:
                        continue
                    if (found := unparse_expression(source)) is not None:
                        assert found == expected, source
                        checked += 1
    assert checked > 20_000, checked


def segment(lines: list[bytes], node: ast.expr) -> str:
    """``ast.get_source_segment`` without splitting the whole file again for every node."""
    assert node.end_lineno is not None and node.end_col_offset is not None
    first, last = node.lineno - 1, node.end_lineno - 1
    if first == last:
        return lines[first][node.col_offset : node.end_col_offset].decode()
    middle = b"".join(lines[first + 1 : last])
    return (lines[first][node.col_offset :] + middle + lines[last][: node.end_col_offset]).decode()


def expected_unparse(source: str) -> str | None:
    with warnings.catch_warnings():
        warnings.simplefilter("ignore")
        try:
            return ast.unparse(ast.parse(source, mode="eval").body)
        except SyntaxError, ValueError:
            return None


SPELLINGS = [
    """t'{f'{a!r:>{"'"}} {{'!s}'""",
    "t'{ x != y  !r }'",
    "t'{a!r:{b!s}}'",
    "'''a\r\nb'''",
    "b'''a\rb'''",
    "r'''a\r\nb'''",
    "f'''{x:a\rb}'''",
    "t'''{a +\r\n b}'''",
    "t'''{a +\r b}'''",
    "f'''{x # c\n=}'''",
    "t'''{a # c\n}'''",
    "t'''{a +# c\n b}'''",
    "t'''{a + '#' # c\n}'''",
    "t'{x!=1:y}'",
    "t'{a!=b!=c:y}'",
    "t'{f'{'!'}'!=b:y}'",
    "t'{f'{a:{b!r}>3}'!=c:y}'",
    "t'{a != f'{'#'}' != a:y}'",
    "t'{a != f'{'#'}':y}'",
    "t'''{'\\'' # !=\n!r}'''",
    "f'{f'{'!'}{x=}'=:y}'",
    "t'{a if b!=c else d:>3}'",
    "f'{x!=1=:y}'",
    "t'{x!=1}'",
    "t'{x!=1!r}'",
    "t'{a[b!=c]:y}'",
    "t'{\"!\":y}'",
    "f'{x = !r}'",
    "t'{ x = }'",
    "967742817868973.25",
    "2126528249093299.25j",
    "9007199254740993.0",
    "5e-324",
    "1e16",
    "9" * 4300,
    "9" * 4301,
    "(yield from x)",
    "(yield)",
    "(yield x)",
    "lambda *, a=1, b: a",
    "f'{ {1} }'",
    "b'\\'\"'",
    "0O17",
    "0B1_0",
    "f'\\'\"\\'\\'\\'\"\"\"{x}'",
    "f'\\'\"\\'\\'\\'\"\"\"{x}\\n'",
    "f'{x}\\'\"\\'\\'\\'\"\"\"'",
    "f'{x:\\'\"\\'\\'\\'\"\"\"}'",
    "t'''{a + \"'\" # c\n}'''",
    "t'''{x:{a # c\n}}'''",
    "f'''{a!r # c\n}'''",
    "f'''{a + \"'\"}\\'\\'\\'\"\"\"'''",
    "f\"{'a'}\\'\\'\\'\\\"\\\"\\\"\"",
    "f'''{x!r:{'\"'}}\\'\\'\\'\"\"\"'''",
    "f'''{\"'\" + '\"'}\\'\\'\\''''",
    "f'''{\"'\" + '\"'}\"\"\"'''",
    "0o" + "7" * 30,
    "0b" + "1" * 70,
    "f'''{'\"\"\"'}\\'\\'\\''''",
    "f'''{'\"\"\"'}\\'\\'\\'x'''",
    "t'''{'\"\"\"'}\\'\\'\\''''",
    "f'''{'\"\"\"' + \"\\'\\'\\'\"}'''",
    "'a' f'{x}'",
    "'' f'{x}'",
    'f"{\'a\'}b\\""',
    "f\"{x}'''\\\"\"",
    "b'\\t'",
    "b'\\r'",
    "'\\r'",
    "f'\\r{x}'",
    "a > b",
    "lambda a: a",
    "b'\\\\'",
    "7.120236347223045e-307",
    "0.001",
    "1e309",
    "[x async for x in y]",
    "f'{x!a}'",
    "f'\\u2028{x}'",
    "f'\\U000e0001{x}'",
    'f"""{"\'\'\'" + \'"""\'}"""',
]


@pytest.mark.parametrize("source", SPELLINGS)
def test_spellings(source: str) -> None:
    assert unparse_expression(source) == expected_unparse(source)
