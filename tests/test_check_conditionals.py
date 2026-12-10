from __future__ import annotations

import importlib.util
import re
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "check_conditionals", ROOT / "scripts" / "check_conditionals.py"
)
assert spec is not None and spec.loader is not None
check_conditionals: Any = importlib.util.module_from_spec(spec)
sys.modules["check_conditionals"] = check_conditionals
spec.loader.exec_module(check_conditionals)


def flagged(tmp_path: Path, rel: str, source: str) -> list[tuple[int, str]]:
    path = tmp_path / rel
    path.write_text(source)
    problems = check_conditionals.findings(path, rel)
    return [
        (int(line), f"chain {chain[1]}" if (chain := re.search(r"with (\d+)", text)) else "nested")
        for line, text in (re.match(rf"{rel}:(\d+):\d+: (.*)", p).groups() for p in problems)
    ]


# fmt: off
CASES = [
    ("a.py", "x = a if b else c\n", []),
    ("a.py", "x = a if b else c if d else e\n", [(1, "nested")]),
    ("a.py", "x = (a if b else c) if d else e\n", [(1, "nested")]),
    ("a.py", "x = a if (b if c else d) else e\n", [(1, "nested")]),
    ("a.py", "if a:\n    x\nelif b:\n    y\nelse:\n    z\n", []),
    ("a.py", "if a:\n    x\nelif b:\n    y\nelif c:\n    z\n", [(1, "chain 3")]),
    ("a.py", "if a:\n    x\nelse:\n    if b:\n        y\n    elif c:\n        z\n", [(1, "chain 3")]),
    ("a.py", "if a:\n    if b:\n        x\n    else:\n        y\nelse:\n    z\n", [(1, "nested")]),
    ("a.py", "if a:\n    if b:\n        x\n    else:\n        y\n", []),
    ("a.py", "if a:\n    x\nelif b:\n    if c:\n        y\n    else:\n        z\nelse:\n    w\n", [(3, "nested")]),
    ("a.py", "if a:\n    x\nelif b if c else d:\n    y\nelse:\n    w\n", [(3, "nested")]),
    ("a.py", "if a:\n    x\nelif b:\n    if c:\n        y\n    else:\n        z\n", []),
    ("a.py", "if a:\n    x\nelse:\n    # why\n    if b:\n        y\n    elif c:\n        z\n", [(1, "chain 3")]),
    ("a.rs", "fn f() -> u8 { if a { 1 } else if b { 2 } else { 3 } }\n", []),
    ("a.rs", "fn f() { if a {} else if b {} else if c {} }\n", [(1, "chain 3")]),
    ("a.rs", "fn f() { if a {} else { if b {} else if c {} } }\n", [(1, "chain 3")]),
    ("a.rs", "fn f() -> u8 { if a { if b { 1 } else { 2 } } else { 3 } }\n", [(1, "nested")]),
    ("a.rs", "fn f() { if a { if b { x(); } else { y(); } } else { z(); } }\n", [(1, "nested")]),
    ("a.rs", "fn f() -> u8 { match x { _ if a => 1, _ if b => 2, _ => 3 } }\n", []),
    ("a.rs", "fn f() -> u8 { match x { _ if a => 1, _ if b => 2, _ if c => 3, _ => 4 } }\n", [(1, "chain 3")]),
    ("a.rs", "fn f() -> u8 { match x { 0 => 0, _ if a => 1, _ if b => 2, _ if c => 3, _ => 4 } }\n", []),
    ("a.py", "match x:\n    case _ if a:\n        y\n    case _ if b:\n        y\n    case _ if c:\n        y\n", [(1, "chain 3")]),
    ("a.go", "package a\n\nfunc f() {\n\tif a {\n\t} else if b {\n\t}\n}\n", []),
    ("a.go", "package a\n\nfunc f() {\n\tif a {\n\t} else if b {\n\t} else if c {\n\t}\n}\n", [(4, "chain 3")]),
    ("a.js", "x = a ? b : c;\n", []),
    ("a.js", "x = a ? b : c ? d : e;\n", [(1, "nested")]),
    ("a.mjs", "if (a) x(); else if (b) y(); else if (c) z();\n", [(1, "chain 3")]),
    ("a.ts", "const x: number = a ? (b ? 1 : 2) : 3;\n", [(1, "nested")]),
    ("a.ts", "if (a) {} else { if (b) {} else if (c) {} }\n", [(1, "chain 3")]),
]
# fmt: on


@pytest.mark.parametrize(("rel", "source", "expected"), CASES)
def test_findings(tmp_path: Path, rel: str, source: str, expected: list[tuple[int, str]]) -> None:
    assert flagged(tmp_path, rel, source) == expected


def test_main_reports_and_fails(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    subprocess.run(["git", "init", "-q"], cwd=tmp_path, check=True)
    (tmp_path / "flat.py").write_text("x = a if b else c\n")
    (tmp_path / "notes.txt").write_text("a if b else c if d else e\n")
    subprocess.run(["git", "add", "."], cwd=tmp_path, check=True)
    monkeypatch.setattr(check_conditionals, "ROOT", tmp_path)
    assert check_conditionals.main([]) == 0
    (tmp_path / "nested.py").write_text("x = a if b else c if d else e\n")
    assert check_conditionals.main(["nested.py", "notes.txt"]) == 1
    assert capsys.readouterr().err.startswith("nested.py:1:5: conditional nested")


def test_the_repository_has_none() -> None:
    assert check_conditionals.main([]) == 0
