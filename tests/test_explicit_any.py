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


def python_sites(path: str, source: str) -> set[tuple[str, str]]:
    tree = ast.parse(source)
    parents = {child: node for node in ast.walk(tree) for child in ast.iter_child_nodes(node)}
    found = set()
    for node in ast.walk(tree):
        if not (isinstance(node, ast.Name) and node.id == "Any") and not (
            isinstance(node, ast.Attribute) and node.attr == "Any"
        ):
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
    ("a.ts", "export type Engine = (r: unknown) => any;\n", {("a.ts", "Engine")}),
    ("a.ts", "const many = 'any'; // any\n/* any */ let x = `any`;\n", set()),
]
# fmt: on


def test_sites_name_the_definition_that_spells_any() -> None:
    for path, source, expected in CASES:
        sites = python_sites if path.endswith(".py") else typescript_sites
        assert sites(path, source) == expected, source
