from __future__ import annotations

import ast
import re
import subprocess
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
ADR = ROOT / "adr" / "0023-explicit-any.md"
CHECKED = re.compile(r"^(src/|examples/|editors/vscode/src/|npm/[^/]+/[^/]+\.d\.ts$)")
SITE = re.compile(r"^\| `([^`]+)` `([^`]+)` \|", re.M)
TS_NOISE = re.compile(
    r"//[^\n]*|/\*.*?\*/|'(?:\\.|[^'\\\n])*'|\"(?:\\.|[^\"\\\n])*\"|`(?:\\.|[^`\\])*`", re.S
)
TS_NAME = re.compile(r"\b(?:type|interface|const|let|var|function|class)\s+(\w+)")


def spells_any(node: ast.AST, aliases: set[str], in_type: bool) -> bool:
    if isinstance(node, ast.Name):
        return node.id in aliases
    if isinstance(node, ast.Attribute):
        return node.attr == "Any"
    if in_type and isinstance(node, ast.Constant) and isinstance(node.value, str):
        try:
            parsed = ast.parse(node.value, mode="eval")
        except SyntaxError:
            return False
        return any(spells_any(inner, aliases, True) for inner in ast.walk(parsed))
    return False


def type_position(node: ast.AST, parent: ast.AST, grandparent: ast.AST | None) -> bool:
    match parent:
        case ast.arg() | ast.AnnAssign():
            return parent.annotation is node
        case ast.FunctionDef() | ast.AsyncFunctionDef():
            return parent.returns is node
        case ast.Subscript() | ast.BinOp():
            return True
        case ast.Tuple():
            return isinstance(grandparent, ast.Subscript)
        case ast.Call():
            return ast.unparse(parent.func).endswith("cast") and parent.args[:1] == [node]
    return False


def python_sites(path: str, source: str) -> set[tuple[str, str]]:
    tree = ast.parse(source)
    parents = {child: node for node in ast.walk(tree) for child in ast.iter_child_nodes(node)}
    aliases = {"Any"} | {
        alias.asname or alias.name
        for node in ast.walk(tree)
        if isinstance(node, ast.ImportFrom) and node.module in {"typing", "typing_extensions"}
        for alias in node.names
        if alias.name == "Any"
    }
    found = set()
    for node in ast.walk(tree):
        parent = parents.get(node)
        in_type = parent is not None and type_position(node, parent, parents.get(parent))
        if not spells_any(node, aliases, in_type):
            continue
        names: list[str] = []
        while node in parents:
            node = parents[node]
            if isinstance(node, ast.FunctionDef | ast.AsyncFunctionDef):
                names = [node.name]
            elif isinstance(node, ast.ClassDef):
                names = [node.name, *names]
            elif isinstance(node, ast.AnnAssign | ast.TypeAlias) and not names:
                names = [ast.unparse(node.target if isinstance(node, ast.AnnAssign) else node.name)]
            elif isinstance(node, ast.Assign) and not names:
                names = [ast.unparse(node.targets[0])]
        found.add((path, ".".join(names) or "<module>"))
    return found


def typescript_sites(path: str, source: str) -> set[tuple[str, str]]:
    code = TS_NOISE.sub(lambda match: re.sub(r"[^\n]", " ", match.group()), source)
    found = set()
    for line in code.splitlines():
        if re.search(r"\bany\b", line):
            name = TS_NAME.search(line)
            found.add((path, name.group(1) if name else line.strip()))
    return found


def code_sites() -> set[tuple[str, str]]:
    files = subprocess.run(
        ["git", "ls-files", "*.py", "*.pyi", "*.ts"],
        cwd=ROOT,
        capture_output=True,
        text=True,
        check=True,
    ).stdout.split()
    found = set()
    for path in filter(CHECKED.match, files):
        source = (ROOT / path).read_text()
        found |= (
            python_sites(path, source)
            if path.endswith((".py", ".pyi"))
            else typescript_sites(path, source)
        )
    return found


def test_every_explicit_any_is_explained_in_the_adr() -> None:
    explained = set(SITE.findall(ADR.read_text()))
    assert code_sites() - explained == set(), (
        "type it, or explain why nothing else fits in adr/0023"
    )
    assert explained - code_sites() == set(), "drop the row of a site that no longer uses Any"


# fmt: off
CASES = [
    ("a.py", "from typing import Any\nx: Any = 1\n", {("a.py", "x")}),
    ("a.py", "import typing\nclass A:\n    y: typing.Any\n    def f(self, z: list[t.Any]) -> None: ...\n", {("a.py", "A.y"), ("a.py", "A.f")}),
    ("a.py", "T = TypeVar('T', default=Any)\ntype R = dict[str, Any]\n", {("a.py", "T"), ("a.py", "R")}),
    ("a.py", "x: object = 'Any'\n# Any\n", set()),
    ("a.py", "from typing import Any as A\nx: A = 1\n", {("a.py", "x")}),
    ("a.py", "x: 'Any' = 1\ndef f(y: 'dict[str, Any]'): ...\nz = cast('Any', 1)\n", {("a.py", "x"), ("a.py", "f"), ("a.py", "z")}),
    ("a.py", "w = SQL[\"list['Any']\"]\ndoc = 'Any'\n", {("a.py", "w")}),
    ("a.ts", "export type Engine = (r: unknown) => any;\n", {("a.ts", "Engine")}),
    ("a.ts", "const many = 'any'; // any\n/* any */ let x = `any`;\n", set()),
]
# fmt: on


def test_sites_name_the_definition_that_spells_any() -> None:
    for path, source, expected in CASES:
        sites = python_sites if path.endswith(".py") else typescript_sites
        assert sites(path, source) == expected, source
