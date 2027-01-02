from __future__ import annotations

import importlib
import io
import json
import re
import subprocess
import sys
from pathlib import Path

import pytest

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))

agent_check = importlib.import_module("agent_check")
check_clippy = importlib.import_module("check_clippy")
check_duplicates = importlib.import_module("check_duplicates")
check_escapes = importlib.import_module("check_escapes")
agent_stop = importlib.import_module("agent_stop")
check_spec_first = importlib.import_module("check_spec_first")


def message(
    path: str, line: int, lint: str | None, level: str = "warning", text: str = "", column: int = 1
) -> str:
    span = {"file_name": path, "line_start": line, "column_start": column, "is_primary": True}
    found = {
        "message": text,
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
        ("rust/crates/a/src/lib.rs", (3, 1), "clippy::too_many_arguments"),
        ("rust/crates/a/src/lib.rs", (5, 1), "error"),
        ("rust/crates/a/src/lib.rs", (9, 1), "clippy::too_many_arguments"),
    ]


def test_clippy_counts_generated_code_under_a_name_every_machine_shares() -> None:
    built = "/home/runner/work/sqlty/rust/target/debug/build/sqlty-sql-4fb5e0691ac4da33/out/inference_rules.rs"
    assert check_clippy.source(built) == "generated/sqlty-sql/inference_rules.rs"
    assert check_clippy.source("crates/a/src/lib.rs") == "rust/crates/a/src/lib.rs"


def test_clippy_ratchets_hash_iteration_but_never_io() -> None:
    lint = "clippy::disallowed_methods"
    hashed = "use of a disallowed method `std::collections::HashMap::keys`"
    lines = [
        message("crates/a/src/lib.rs", 3, lint, text=hashed),
        message(
            "crates/a/src/lib.rs",
            3,
            lint,
            text="use of a disallowed method `std::fs::read`",
            column=20,
        ),
    ]
    baseline = check_clippy.parse_baseline(
        "rust/crates/a/src/lib.rs clippy::disallowed_methods(hash) 2\n"
    )
    problems, counts = check_clippy.judge(check_clippy.diagnostics(lines), baseline)
    assert problems == ["crates/a/src/lib.rs:3 clippy::disallowed_methods\n"]
    assert (
        check_clippy.render(counts)
        == "rust/crates/a/src/lib.rs clippy::disallowed_methods(hash) 1\n"
    )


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


def test_rust_formatting_rewrites_only_the_edited_file(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    (tmp_path / "rust-toolchain.toml").write_text((ROOT / "rust-toolchain.toml").read_text())
    monkeypatch.delenv("RUSTUP_TOOLCHAIN", raising=False)
    (tmp_path / "lib.rs").write_text("mod other;\nfn  f( ) {}\n")
    (tmp_path / "other.rs").write_text("fn  g( ) {}\n")
    monkeypatch.setattr(agent_check, "ROOT", tmp_path)
    assert list(agent_check.formatted("lib.rs")) == []
    assert (tmp_path / "lib.rs").read_text() == "mod other;\nfn f() {}\n"
    assert (tmp_path / "other.rs").read_text() == "fn  g( ) {}\n"
    (tmp_path / "lib.rs").write_text("fn f( {\n")
    assert [p.split(": ")[0] for p in agent_check.formatted("lib.rs")] == ["lib.rs"]


def test_duplicates_skip_rust_imports_only() -> None:
    (imports,) = json.loads((ROOT / ".jscpd.json").read_text())["ignorePattern"]
    source = "use a::{\n    B, C,\n};\npub(super) use d::E;\nfn f() {\n    use_it(1);\n}\n"
    assert re.sub(imports, "", source).split() == ["fn", "f()", "{", "use_it(1);", "}"]


def test_duplicates_fail_without_a_base(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(check_duplicates, "ROOT", tmp_path)
    with pytest.raises(SystemExit, match="no merge base"):
        check_duplicates.merge_base()


def test_an_edit_reports_when_jscpd_did_not_run(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(check_duplicates, "ROOT", tmp_path)
    (tmp_path / "a.rs").write_text("fn f() {}\n")
    monkeypatch.setattr(agent_check, "ROOT", tmp_path)
    monkeypatch.setattr(check_duplicates, "merge_base", lambda: "HEAD")
    monkeypatch.setenv("PATH", str(tmp_path))
    (tmp_path / "npx").write_text("#!/bin/sh\necho offline >&2\nexit 1\n")
    (tmp_path / "npx").chmod(0o755)
    assert [p.split(": ")[0] for p in agent_check.duplicates("a.rs")] == ["jscpd did not run"]


@pytest.mark.parametrize(
    ("line", "escape"),
    [
        ("x = f()  # noqa: E501", True),
        ("x: int = y  # type: ignore[assignment]", True),
        ("#[allow(clippy::too_many_arguments)]", True),
        ("#![cfg_attr(coverage_nightly, coverage(off))]", True),
        ("// @ts-expect-error", True),
        ("@pytest.mark.xfail(reason='later')", True),
        ("#[ignore]", True),
        ("\tt.Skip(\"needs postgres\")", True),
        ("assert time.perf_" "counter() - start < 3", True),
        ("assert time.process_" "time() - start < BOUND", True),
        ("    start.elapsed() < " "std::time::Duration::from_secs(5),", True),
        ("skipped = pytest.mark", False),
        ("    assert best_" "of(run, source) < 0.5", True),
        ("    assert elap" "sed < BOUND_SECONDS", True),
        ("while time.monotonic() < deadline:", False),
        ("    while first.elapsed() < Duration::from_secs(3) {", False),
        ("    assert!(stopping.elapsed() < 2 * EXIT_GRACE);", False),
        ("    assert best_of(run, large) < 24 * best_of(run, small) + 0.005", False),
        ("assert time.process_time() - start < 4 * small", False),
        ("    edited * 10 < all.elapsed(),", False),
        ("x = 1  # the type: is int", False),
        ("#[derive(Debug)]", False),
    ],
)
def test_an_edit_that_adds_an_escape_is_reported(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, line: str, escape: bool
) -> None:
    edited = tmp_path / "src" / "probe.py"
    edited.parent.mkdir()
    edited.write_text(f"{line}\n")
    (tmp_path / "examples").mkdir()
    (tmp_path / "examples" / "probe.py").write_text(f"{line}\n")
    monkeypatch.setattr(agent_check, "ROOT", tmp_path)
    assert list(agent_check.escapes("examples/probe.py")) == []
    found = list(agent_check.escapes("src/probe.py"))
    assert found == (["src/probe.py: 1 escapes, 0 allowed: fix the cause (AGENTS.md Code)"] if escape else [])


def test_escapes_may_only_fall() -> None:
    assert check_escapes.judge({"a.rs": 2, "b.rs": 1}, {"a.rs": 2}) == [
        "b.rs: 1 escapes, 0 allowed: fix the cause (AGENTS.md Code)"
    ]


@pytest.mark.parametrize(
    ("event", "files", "found", "code"),
    [
        ({"stop_hook_active": True}, ["a.py"], "ruff failed", 0),
        ({}, [], "ruff failed", 0),
        ({}, ["a.py"], None, 0),
        ({}, ["a.py"], "ruff failed", 2),
    ],
)
def test_the_agent_cannot_finish_while_a_gate_fails(
    monkeypatch: pytest.MonkeyPatch, event: dict[str, bool], files: list[str], found: str | None, code: int
) -> None:
    monkeypatch.setattr(agent_stop, "changed", lambda: files)
    monkeypatch.setattr(agent_stop, "prek", lambda names: found)
    monkeypatch.setattr(sys, "stdin", io.StringIO(json.dumps(event)))
    assert agent_stop.main() == code


def test_changed_files_include_untracked_ones(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(agent_stop, "ROOT", tmp_path)
    git = ["git", "-c", "user.name=t", "-c", "user.email=t@t", "-C", str(tmp_path)]
    subprocess.run([*git, "init", "-q"], check=True)
    (tmp_path / "kept.py").write_text("x = 1\n")
    subprocess.run([*git, "add", "kept.py"], check=True)
    subprocess.run([*git, "commit", "-qm", "kept"], check=True)
    (tmp_path / "kept.py").write_text("x = 2\n")
    (tmp_path / "new.py").write_text("y = 1\n")
    assert agent_stop.changed() == ["kept.py", "new.py"]


@pytest.mark.parametrize(("code", "found"), [(0, None), (1, "ruff....Failed\n- a.py:1: F401")])
def test_prek_reports_only_what_failed(monkeypatch: pytest.MonkeyPatch, code: int, found: str | None) -> None:
    out = "ruff....Failed\n- a.py:1: F401\nmypy....Passed\nty....Skipped\n"
    done = subprocess.CompletedProcess([], code, stdout=out, stderr="")
    monkeypatch.setattr(agent_stop.subprocess, "run", lambda *args, **kwargs: done)
    assert agent_stop.prek(["a.py"]) == found


@pytest.mark.parametrize(
    ("history", "found"),
    [
        ([("spec", ["spec/sql.md", "tests/mdtest/a.md"]), ("code", ["src/sqlty/a.py"])], False),
        ([("spec", ["spec/cli.md", "tests/test_packaging.py"]), ("code", ["src/sqlty/a.py"])], False),
        ([("spec", ["spec/cli.md", "rust/crates/sqlty-project/tests/workspace.rs"]), ("code", ["src/sqlty/a.py"])], False),
        ([("rule", ["docs/reference/rules/a.md", "tests/mdtest/check/a.md"]), ("code", ["rust/crates/sqlty-sql/src/a.rs"])], False),
        ([("spec", ["adr/0011-a.md", "spec/sql.md"]), ("code", ["src/sqlty/a.py"])], False),
        ([("fix\n\nSpec: none (matches r[sql.styles])", ["rust/crates/sqlty-sql/src/a.rs"])], False),
        ([("docs", ["docs/a.md"]), ("tests", ["go/analyzer/a_test.go"])], False),
        ([("code", ["src/sqlty/a.py"]), ("spec", ["spec/sql.md"])], True),
        ([("both", ["spec/sql.md", "rust/crates/sqlty-sql/src/a.rs"])], True),
        ([("plan", ["plans/x.md"]), ("code", ["go/engine/a.go"])], True),
        ([("adr", ["adr/0011-a.md"]), ("code", ["src/sqlty/a.py"])], True),
        ([("guide", ["docs/guide/a.md", "tests/mdtest/a.md"]), ("code", ["rust/crates/sqlty-sql/src/a.rs"])], True),
    ],
)
def test_code_comes_after_its_spec_delta(history: list[tuple[str, list[str]]], found: bool) -> None:
    assert (check_spec_first.problem(history) is not None) == found


def test_spec_first_reads_the_commits_of_the_branch(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(check_spec_first, "ROOT", tmp_path)
    git = ["git", "-c", "user.name=t", "-c", "user.email=t@t", "-C", str(tmp_path)]
    subprocess.run([*git, "init", "-q", "-b", "main"], check=True)
    subprocess.run([*git, "commit", "-q", "--allow-empty", "-m", "base"], check=True)
    (tmp_path / "src").mkdir()
    (tmp_path / "src" / "a.py").write_text("x = 1\n")
    subprocess.run([*git, "add", "src/a.py"], check=True)
    subprocess.run([*git, "commit", "-qm", "code"], check=True)
    assert check_spec_first.commits("HEAD~1") == [("code\n\n", ["src/a.py"])]
    assert check_spec_first.main(["HEAD~1"]) == 1
    assert check_spec_first.main(["HEAD"]) == 0
    subprocess.run([*git, "checkout", "-q", "-b", "merged", "HEAD~1"], check=True)
    subprocess.run([*git, "merge", "-q", "--no-ff", "main", "-m", "merge"], check=True)
    assert check_spec_first.main(["HEAD~1", "main"]) == 1


def test_escapes_are_lowered_and_never_above_main(tmp_path: Path, monkeypatch: pytest.MonkeyPatch) -> None:
    monkeypatch.setattr(check_escapes, "BASELINE", tmp_path / "escape-baseline.txt")
    monkeypatch.setattr(check_escapes, "counts", lambda: {"a.py": 1, "b.py": 2})
    monkeypatch.setattr(check_escapes, "main_baseline", lambda: {"a.py": 3, "b.py": 1})
    check_escapes.BASELINE.write_text("a.py 3\nb.py 2\n")
    assert check_escapes.main([]) == 1
    assert check_escapes.BASELINE.read_text() == "a.py 1\nb.py 1\n"
    assert check_escapes.main(["--init"]) == 0
    assert check_escapes.BASELINE.read_text() == "a.py 1\nb.py 2\n"
