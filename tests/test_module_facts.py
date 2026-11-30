"""Differential test of ``sqlty_python::module``: what Rust reads of a module against ``ast``.

The corpus is every Python file of the repository and every Python block of the Markdown
tests; ``rust/fuzz`` (``facts``) generates modules nesting imports, aliases, driver bindings
and calls in every block kind. Driver calls are left to the driver tests.
"""

from __future__ import annotations

import ast
import itertools
import re
from pathlib import Path

import pytest

from sqlty.core import ParsedSource

ROOT = Path(__file__).parent.parent
WRAPPERS = ("SQL", "sqlty.SQL", "Q", "x.SQL")


TYPING = frozenset({"typing", "typing_extensions"})


def imports(tree: ast.Module) -> list[ast.Import | ast.ImportFrom]:
    return [node for node in ast.walk(tree) if isinstance(node, ast.Import | ast.ImportFrom)]


def typing_aliases(tree: ast.Module) -> dict[str, str]:
    aliases: dict[str, str] = {}
    for node in imports(tree):
        if isinstance(node, ast.ImportFrom):
            if node.module in TYPING:
                aliases |= {a.asname or a.name: a.name for a in node.names}
        else:
            aliases |= {a.asname or a.name: a.name for a in node.names if a.name in TYPING}
    return aliases


def imported_names(tree: ast.Module) -> dict[str, str]:
    names: dict[str, str] = {}
    for node in imports(tree):
        if isinstance(node, ast.ImportFrom):
            if node.module and not node.level:
                for a in node.names:
                    names.setdefault(a.asname or a.name, f"{node.module}.{a.name}")
        else:
            for a in node.names:
                root = a.name.partition(".")[0]
                names.setdefault(a.asname or root, a.name if a.asname else root)
    return names


def is_any(node: ast.expr, aliases: dict[str, str]) -> bool:
    if isinstance(node, ast.Constant) and isinstance(node.value, str):
        try:
            node = ast.parse(node.value, mode="eval").body
        except SyntaxError, ValueError:
            return False
    if (
        isinstance(node, ast.Subscript)
        and typing_name(node.value, aliases) == "Annotated"
        and isinstance(node.slice, ast.Tuple)
    ):
        return is_any(node.slice.elts[0], aliases)
    return typing_name(node, aliases) == "Any"


def typing_name(node: ast.expr, aliases: dict[str, str]) -> str | None:
    if isinstance(node, ast.Name):
        return aliases.get(node.id)
    if (
        isinstance(node, ast.Attribute)
        and isinstance(node.value, ast.Name)
        and aliases.get(node.value.id) in TYPING
    ):
        return node.attr
    return None


def any_calls(tree: ast.Module, text: str, wrapper: str) -> list[int]:
    aliases = typing_aliases(tree)
    starts = [0, *itertools.accumulate(map(len, text.encode().splitlines(keepends=True)))]
    offsets = []
    for call in ast.walk(tree):
        if not isinstance(call, ast.Call) or not isinstance(call.func, ast.Subscript):
            continue
        if not is_any(call.func.slice, aliases):
            continue
        name = ast.unparse(call.func.value)
        if name == wrapper or name.endswith(f".{wrapper}"):
            offsets.append(starts[call.func.value.lineno - 1] + call.func.value.col_offset)
    return sorted(offsets)


def assert_same(text: str) -> None:
    try:
        tree = ast.parse(text)
    except SyntaxError, ValueError:
        return
    rust = ParsedSource(text).facts
    assert rust is not None, f"ruff rejects what ast parses:\n{text}"
    calls = [node for node in ast.walk(tree) if isinstance(node, ast.Call)]
    assert rust.names == sorted({c.func.id for c in calls if isinstance(c.func, ast.Name)}), text
    assert rust.attributes == sorted(
        {c.func.attr for c in calls if isinstance(c.func, ast.Attribute)}
    ), text
    assert rust.imports == [
        (alias.asname or alias.name, alias.name, None, 0)
        if isinstance(node, ast.Import)
        else (alias.asname or alias.name, alias.name, node.module or "", node.level)
        for node in imports(tree)
        for alias in node.names
    ], text
    assert dict(rust.typing_aliases) == typing_aliases(tree), text
    assert ParsedSource(text).imported_names == imported_names(tree), text
    for wrapper in WRAPPERS:
        found = [o for o, name in rust.any_calls if name == wrapper or name.endswith(f".{wrapper}")]
        assert found == any_calls(tree, text, wrapper), (wrapper, text)


# Projects of the `sqlty` executable cases, with files that are not UTF-8 on purpose.
CLI_CASES = ROOT / "rust" / "crates" / "sqlty-cli" / "tests" / "cli"


def _corpus() -> list[tuple[str, str]]:
    found = [
        (str(path.relative_to(ROOT)), path.read_text())
        for path in sorted(ROOT.glob("**/*.py"))
        if ".venv" not in path.parts
        and "target" not in path.parts
        and not path.is_relative_to(CLI_CASES)
    ]
    for path in sorted((ROOT / "tests" / "mdtest").glob("**/*.md")):
        for index, block in enumerate(
            re.findall(r"```python\n(.*?)```", path.read_text(), re.DOTALL)
        ):
            found.append((f"{path.relative_to(ROOT)}#{index}", block))
    return found


@pytest.mark.parametrize(
    ("name", "text"), _corpus(), ids=lambda value: value if "/" in value else ""
)
def test_corpus(name: str, text: str) -> None:
    assert_same(text)
