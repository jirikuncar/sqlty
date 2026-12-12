from __future__ import annotations

import importlib
import io
import json
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

agent_check = importlib.import_module("agent_check")
check_clippy = importlib.import_module("check_clippy")
check_duplicates = importlib.import_module("check_duplicates")


def message(path: str, line: int, lint: str | None, level: str = "warning") -> str:
    span = {"file_name": path, "line_start": line, "is_primary": True}
    found = {
        "level": level,
        "code": lint and {"code": lint},
        "spans": [span],
        "rendered": f"{path}:{line} {lint}\n",
    }
    return json.dumps({"reason": "compiler-message", "message": found})


LINES = [
    message("crates/a/src/lib.rs", 3, "clippy::too_many_arguments"),
    message("crates/a/src/lib.rs", 3, "clippy::too_many_arguments"),
    message("crates/a/src/lib.rs", 9, "clippy::too_many_arguments"),
    message("crates/a/src/lib.rs", 5, None, "error"),
    json.dumps({"reason": "build-finished"}),
    "Compiling a",
]


def test_clippy_reads_each_site_once() -> None:
    assert sorted(check_clippy.diagnostics(LINES)) == [
        ("rust/crates/a/src/lib.rs", 3, "clippy::too_many_arguments"),
        ("rust/crates/a/src/lib.rs", 5, "error"),
        ("rust/crates/a/src/lib.rs", 9, "clippy::too_many_arguments"),
    ]


# fmt: off
@pytest.mark.parametrize(("allowed", "failing"), [
    (2, ["crates/a/src/lib.rs:5 None\n"]),
    (1, ["crates/a/src/lib.rs:3 clippy::too_many_arguments\n", "crates/a/src/lib.rs:5 None\n", "crates/a/src/lib.rs:9 clippy::too_many_arguments\n"]),
])
# fmt: on
def test_clippy_fails_on_warnings_and_on_more_than_the_baseline(allowed: int, failing: list[str]) -> None:
    baseline = check_clippy.parse_baseline(f"rust/crates/a/src/lib.rs clippy::too_many_arguments {allowed}\n")
    problems, counts = check_clippy.judge(check_clippy.diagnostics(LINES), baseline)
    assert problems == failing
    assert check_clippy.render(counts) == "rust/crates/a/src/lib.rs clippy::too_many_arguments 2\n"


def test_duplicates_report_only_new_clones_of_the_files_named(monkeypatch: pytest.MonkeyPatch) -> None:
    report = {
        "duplicates": [
            {"isNew": True, "lines": 7, "firstFile": {"name": "a.rs", "start": 1}, "secondFile": {"name": "b.rs", "start": 9}},
            {"isNew": False, "lines": 8, "firstFile": {"name": "c.rs", "start": 1}, "secondFile": {"name": "d.rs", "start": 2}},
        ]
    }
    monkeypatch.setattr(check_duplicates, "scan", lambda base: check_duplicates.new_clones(report))
    assert check_duplicates.main(["--base", "HEAD", "b.rs"]) == f"a.rs:1: 7 lines repeat b.rs:9: {check_duplicates.HINT}"
    assert check_duplicates.main(["--base", "HEAD", "c.rs"]) is None


def test_an_edit_gets_the_problems_of_its_file(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    edited = tmp_path / "scripts" / "probe.py"
    edited.parent.mkdir()
    edited.write_text("# why\ndef f(a):\n    return (1 if a else 2) if a > 0 else 3\n")
    monkeypatch.setattr(agent_check, "ROOT", tmp_path)
    monkeypatch.setattr(check_duplicates, "main", lambda files: f"{files[0]}:1: copied")
    monkeypatch.setattr(sys, "stdin", io.StringIO(json.dumps({"tool_input": {"file_path": str(edited)}})))
    assert agent_check.main() == 2
    assert [p.split(": ")[1] for p in agent_check.problems("scripts/probe.py")] == [
        "conditional nested in a condition or branch of another",
        "1 comments, 0 allowed (lines 1)",
        "copied",
    ]


def test_an_edit_outside_the_repository_is_not_checked(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(sys, "stdin", io.StringIO(json.dumps({"tool_input": {"file_path": str(tmp_path / "x.py")}})))
    assert agent_check.main() == 0
    assert agent_check.problems("README.md") == []
