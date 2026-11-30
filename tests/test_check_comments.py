from __future__ import annotations

import importlib.util
import subprocess
import sys
from pathlib import Path
from typing import Any

import pytest

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "check_comments", ROOT / "scripts" / "check_comments.py"
)
assert spec is not None and spec.loader is not None
check_comments: Any = importlib.util.module_from_spec(spec)
sys.modules["check_comments"] = check_comments
spec.loader.exec_module(check_comments)


def found(tmp_path: Path, rel: str, source: str) -> list[tuple[int, str]]:
    path = tmp_path / rel
    path.parent.mkdir(parents=True, exist_ok=True)
    path.write_text(source)
    return [(c.line, c.text) for c in check_comments.comments(path, rel)]


# fmt: off
CASES = [
    ("a.py", 'x = "# no"  # yes\n# own\n', [(1, "# yes"), (2, "# own")]),
    ("a.py", "#!/usr/bin/env python\n# type: ignore\nx = 1  # noqa: E501\n", []),
    ("a.py", "# /// script\n# dependencies = []\n# ///\n# coding: sqlty\n# pragma: no cover\n", []),
    ("a.py", "# ///\n# type checkers read this\n", [(1, "# ///"), (2, "# type checkers read this")]),
    ("src/sqlty/a.py", 'if MYPY:\n    def f():\n        """Doc."""\n', []),
    ("src/sqlty/_a.pyi", 'def f():\n    """Doc."""\n', []),
    ("a.py", '"""Doc."""\ndef f():\n    """Doc."""\n', [(1, '"""Doc."""'), (3, '"""Doc."""')]),
    ("a.py", '"""Usage."""\nprint(__doc__)\n', []),
    ("src/sqlty/a.py", '"""Doc."""\nclass A:\n    def f(self):\n        """Doc."""\n', []),
    ("src/sqlty/a.py", 'def _f():\n    """Doc."""\ndef g():\n    def h():\n        """Doc."""\n', [(2, '"""Doc."""'), (5, '"""Doc."""')]),
    ("src/sqlty/_a.py", 'def f():\n    """Doc."""\n', [(2, '"""Doc."""')]),
    ("a.rs", 'let s = "// no"; // yes\n/// doc\nfn f() {}\n', [(1, "// yes"), (2, "/// doc")]),
    ("a.rs", "/* a /* nested */ still */ x\n/** doc */\nfn f() {}\n", [(1, "/* a /* nested */ still */"), (2, "/** doc */")]),
    ("a.rs", 'r#"// raw "# ; \'"\'; \'a; // yes\n', [(1, "// yes")]),
    ("a.rs", "// SAFETY: the pointer is valid\nunsafe {}\n", []),
    ("a.rs", "/// doc\n#[expect(\n    dead_code,\n)]\npub fn f() {}\n", []),
    ("a.rs", "pub enum E {\n    /// v\n    V {\n        /// f\n        f: u8,\n    },\n}\n", []),
    ("a.rs", "enum E {\n    /// v\n    V,\n}\n", [(2, "/// v")]),
    ("a.rs", "#[derive(Debug, Parser)]\n#[command(\n    name = \"x\",\n)]\nstruct C {\n    /// help\n    x: u8,\n}\n", []),
    ("a.rs", "/// d\n#[pyfunction]\nfn f() {}\n", []),
    ("a.rs", "//! module\n", [(1, "//! module")]),
    ("build.rs", "//! crate\n", []),
    ("a.ts", "const r = /\\/\\/[/]/; // yes\n", [(1, "// yes")]),
    ("a.ts", "const t = `${a /* in */}` + `//`; x = a / b // yes\n", [(1, "/* in */"), (1, "// yes")]),
    ("a.js", "// eslint-disable-next-line\n/** JSDoc */\n// @ts-check\nreturn /x/;\n", [(2, "/** JSDoc */")]),
    ("npm/x/a.d.ts", "/** Public. */\nexport function f(): void;\n", []),
    ("a.mjs", "const s = \'it\\\'s // no\';\n", []),
    ("a.go", "// Package a does.\npackage a\n\n// F does.\n// More.\nfunc F() {} // yes\n", [(6, "// yes")]),
    ("a.go", "//go:embed x\nvar x string\n\n// loose\n\nvar y = `//`\n// g does.\nfunc g() {}\n", [(4, "// loose"), (7, "// g does.")]),
    ("a.go", "// #include <x.h>\nimport \"C\"\n", []),
    ("a_test.go", "// T does.\nfunc T() {}\n", [(1, "// T does.")]),
    ("a.sh", "#!/bin/sh\necho \'#no\' \"#no\" a#b # yes\n# shellcheck disable=SC2086\n", [(2, "# yes")]),
]
# fmt: on


@pytest.mark.parametrize(("rel", "source", "expected"), CASES)
def test_comments_found(
    tmp_path: Path, rel: str, source: str, expected: list[tuple[int, str]]
) -> None:
    assert found(tmp_path, rel, source) == expected


def test_a_pub_module_keeps_its_docs(tmp_path: Path) -> None:
    (tmp_path / "lib.rs").write_text("pub mod a;\nmod b;\n")
    assert found(tmp_path, "a.rs", "//! Public.\n") == []
    assert found(tmp_path, "b.rs", "//! Private.\n") == [(1, "//! Private.")]
    (tmp_path / "a").mkdir()
    (tmp_path / "a.rs").write_text("pub mod c;\n")
    assert found(tmp_path, "a/c.rs", "//! Public.\n") == []


@pytest.fixture
def repo(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> Path:
    subprocess.run(["git", "init", "-q"], cwd=tmp_path, check=True)
    (tmp_path / "scripts").mkdir()
    (tmp_path / "a.py").write_text("# one\n# two\n")
    (tmp_path / "b.rs").write_text("fn f() {}\n")
    (tmp_path / "tests" / "typechecks").mkdir(parents=True)
    (tmp_path / "tests" / "typechecks" / "c.py").write_text("# fixture\n")
    subprocess.run(["git", "add", "."], cwd=tmp_path, check=True)
    monkeypatch.setattr(check_comments, "ROOT", tmp_path)
    monkeypatch.setattr(check_comments, "BASELINE", tmp_path / "scripts" / "comment-baseline.txt")
    return tmp_path


def baseline(repo: Path) -> str:
    return (repo / "scripts" / "comment-baseline.txt").read_text()


def git(repo: Path, *args: str) -> None:
    subprocess.run(["git", *args], cwd=repo, check=True, capture_output=True)


def test_init_records_the_counts(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    assert check_comments.main([]) == 1
    assert "missing" in capsys.readouterr().out
    assert check_comments.main(["--init"]) == 0
    assert baseline(repo) == "a.py 2\n"
    assert check_comments.main([]) == 0


def test_a_new_comment_fails(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    check_comments.main(["--init"])
    (repo / "b.rs").write_text("// new\nfn f() {}\n")
    assert check_comments.main([]) == 1
    assert "b.rs: 1 comments, 0 allowed." in capsys.readouterr().out
    assert baseline(repo) == "a.py 2\n"


def test_a_deleted_comment_lowers_the_baseline(
    repo: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    check_comments.main(["--init"])
    (repo / "a.py").write_text("# one\n")
    assert check_comments.main([]) == 1
    assert "stage it" in capsys.readouterr().out
    assert baseline(repo) == "a.py 1\n"
    (repo / "a.py").write_text("")
    check_comments.main([])
    assert baseline(repo) == ""
    assert check_comments.main([]) == 0


def test_the_baseline_may_not_rise_above_main(
    repo: Path, capsys: pytest.CaptureFixture[str]
) -> None:
    check_comments.main(["--init"])
    git(repo, "add", ".")
    git(repo, "-c", "user.name=t", "-c", "user.email=t@t", "commit", "-qm", "base")
    git(repo, "update-ref", "refs/remotes/origin/main", "HEAD")
    (repo / "scripts" / "comment-baseline.txt").write_text("a.py 2\nb.rs 1\n")
    (repo / "b.rs").write_text("// new\nfn f() {}\n")
    assert check_comments.main([]) == 1
    assert "3 comments allowed, 2 on main." in capsys.readouterr().out
    (repo / "scripts" / "comment-baseline.txt").write_text("a.py 3\n")
    (repo / "a.py").write_text("# one\n# two\n# three\n")
    assert check_comments.main([]) == 1
    assert "a.py: 3 allowed, 2 on main." in capsys.readouterr().out


def test_list_prints_every_comment(repo: Path, capsys: pytest.CaptureFixture[str]) -> None:
    assert check_comments.main(["--list"]) == 0
    assert capsys.readouterr().out == "a.py:1: # one\na.py:2: # two\n"
