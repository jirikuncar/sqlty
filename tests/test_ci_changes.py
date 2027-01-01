from __future__ import annotations

import importlib.util
import os
import subprocess
from pathlib import Path
from typing import Any

import pytest

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location("ci_changes", ROOT / "scripts" / "ci_changes.py")
assert spec is not None and spec.loader is not None
ci_changes: Any = importlib.util.module_from_spec(spec)
spec.loader.exec_module(ci_changes)

CRATES = sorted(p.name for p in (ROOT / "rust" / "crates").iterdir() if p.is_dir())
EVERYTHING = {*CRATES, *ci_changes.PACKAGES}
MDTEST = {"sqlty-sql", "sqlty-python", "sqlty-format"}
FIDELITY = {"pg-fidelity", "mysql-fidelity"}
ENGINE = {"free-threaded", *FIDELITY, "bench", "package"}


def hit(*changed: str) -> set[str]:
    return {name for name, affected in ci_changes.affected(list(changed)).items() if affected}


# fmt: off
@pytest.mark.parametrize(("changed", "expected"), [
    (["README.md"], {"docs"}),
    (["python/README.md"], {"docs", "package", *MDTEST}),
    (["docs/guide/x.md"], {"docs", "site", *FIDELITY, *MDTEST}),
    (["docs/assets/playground/app.js"], {"python", "playground", "site"}),
    (["docs/robots.txt"], {"python", "site"}),
    (["go/analyzer/analyzer.go"], {"go", "playground", "site"}),
    (["overrides/main.html", "zensical.toml", ".github/workflows/docs.yml"], {"site"}),
    ([".github/workflows/docs-preview-cleanup.yml"], {"site"}),
    (["src/sqlty/lexer.py"], {"python", "docs", *ENGINE, "vscode", "site"}),
    ([".github/workflows/vscode.yml"], {"vscode"}),
    (["scripts/compat/run.sh"], {"python", "compat"}),
    ([".github/workflows/compat.yml"], {"compat"}),
    (["rust/mdtest/harness.rs"], MDTEST),
    (["plans/2026-11-19-x.md", ".github/workflows/fuzz.yml"], set()),
    (["CONTRIBUTING.md"], {"docs"}),
    ([".vale/styles/config/vocabularies/SQLTy/accept.txt", ".vale.ini"], {"docs"}),
    ([".python-version", ".vscode/extensions.json"], set()),
    ([".mergify.yml"], set()),
    ([".github/pull_request_template.md"], {"docs"}),
    (["tests/test_docs.py"], {"python", "docs"}),
    (["spec/hosts/go.md"], {"python"}),
    (["skills/sqlty/SKILL.md"], {"sqlty-cli", "sqlty-ext", "python", "docs", *ENGINE, "vscode", "site", *MDTEST}),
    (["npm/wasm/engine.js"], {"playground", "vscode", "site"}),
    (["editors/vscode/src/extension.ts"], {"vscode"}),
    (["editors/zed/src/lib.rs"], {"zed"}),
    (["editors/zed/extension.toml"], {"zed", "python"}),
    (["src/sqlty/__init__.py"], {"python", "docs", *ENGINE, "vscode", "site"}),
    (["Makefile"], {"python", "bench", "playground", "site", "go"}),
    (["tests/test_cli.py"], {"python"}),
    (["tests/test_threads.py"], {"python", "free-threaded"}),
    (["tests/test_pg_describe.py"], {"python", "pg-fidelity"}),
    (["tests/test_server_describe.py"], {"python", "mysql-fidelity"}),
    (["tests/fixtures/driver_values.toml"], {"python", *FIDELITY}),
    (["tests/mdtest/check/x.md"], {"python", *FIDELITY, *MDTEST}),
    (["tests/conftest.py"], {"python", "docs", "free-threaded", *FIDELITY, "bench"}),
    (["benchmarks/synth.py"], {"python", "bench"}),
    (["tests/check_dist.py"], {"python", "package"}),
    (["scripts/stage_skills.sh"], {"python", "package"}),
    (["rust/crates/sqlty-wasm/src/lib.rs"], {"sqlty-wasm", "sqlty-ffi", "vscode", "playground", "site", "go", "fuzz"}),
    (["rust/fuzz/tests/properties/unparse.rs"], {"fuzz"}),
    (["rust/crates/sqlty-cli/src/lib.rs"], {"sqlty-cli", "sqlty-ext", "python", "docs", *ENGINE, "vscode", "site"}),
    (["rust/crates/sqlty-sql/src/lib.rs"], EVERYTHING - {"sqlty-pattern", "sqlty-rules", "sqlty-drivers", "compat", "zed"}),
    (["rust/Cargo.lock"], EVERYTHING),
    (["rust/Cargo.toml"], EVERYTHING),
    (["uv.lock"], {"python", "docs", *ENGINE, "site"}),
    (["somewhere/new.txt"], EVERYTHING),
    (["editors/vscode/syntaxes/sqlty.tmLanguage.json"], EVERYTHING - {"sqlty-pattern", "sqlty-rules", "sqlty-drivers", "compat", "zed"}),
    (["docs/reference/rules/narrow-type.md"], EVERYTHING - {"sqlty-pattern", "sqlty-drivers", "compat", "zed"}),
])
# fmt: on
def test_a_change_runs_its_packages_and_their_dependents(
    changed: list[str], expected: set[str]
) -> None:
    assert hit(*changed) == expected


def test_every_tracked_file_has_a_rule() -> None:
    tracked = subprocess.run(
        ["git", "ls-files"], cwd=ROOT, check=True, capture_output=True, text=True
    ).stdout.split()
    crates = set(CRATES)
    unplaced = [
        path
        for path in tracked
        if ci_changes.owners(path, crates) is None
        and not ci_changes.matches(path, ci_changes.EVERYTHING)
        and path != ci_changes.LOCK
    ]
    assert unplaced == []


def test_no_base_runs_every_package() -> None:
    assert set(ci_changes.affected(None)) == EVERYTHING
    assert all(ci_changes.affected(None).values())


def test_the_extension_crate_runs_with_the_python_package(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    output = tmp_path / "output"
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))
    ci_changes.main([])
    lines = dict(line.split("=", 1) for line in output.read_text().splitlines())
    crates = lines.pop("crates").split()
    assert crates == [name for name in CRATES if name != "sqlty-ext"]
    packages = lines.pop("packages").split()
    assert dict(zip(crates, packages, strict=True))["sqlty-sql"] == "sqlty-sql"
    assert lines.pop("own-crates").split() == crates
    assert lines.pop("own-packages").split() == packages
    assert lines == dict.fromkeys(ci_changes.PACKAGES, "true")


def test_own_crates_leave_out_their_dependents() -> None:
    own = ci_changes.affected(["rust/crates/sqlty-sql/src/lib.rs"], dependents=False)
    assert {name for name, hit in own.items() if hit} == {"sqlty-sql"}


LOCK = """\
[[package]]
name = "sqlty-sql"
version = "0.8.0"
dependencies = ["sqlparser"]

[[package]]
name = "sqlty-lsp"
version = "0.8.0"
dependencies = ["sqlty-sql", "lsp-types 0.97.0"]

[[package]]
name = "sqlparser"
version = "0.64.0"

[[package]]
name = "lsp-types"
version = "0.97.0"
dependencies = ["fluent-uri"]

[[package]]
name = "fluent-uri"
version = "0.1.4"
"""


def test_a_lock_change_runs_the_crates_that_lock_what_changed() -> None:
    bumped = LOCK.replace('"0.1.4"', '"0.1.5"')
    assert ci_changes.locked_crates(LOCK, bumped) == {"sqlty-lsp"}
    removed = LOCK.replace('[[package]]\nname = "fluent-uri"\nversion = "0.1.4"\n', "")
    assert ci_changes.locked_crates(LOCK, removed) == {"sqlty-lsp"}
    assert ci_changes.locked_crates(LOCK, LOCK.replace('"0.64.0"', '"0.65.0"')) == {
        "sqlty-sql",
        "sqlty-lsp",
    }
    assert ci_changes.locked_crates(LOCK, LOCK) == set()
    found = ci_changes.affected(["rust/Cargo.lock"], {"sqlty-lsp"})
    assert {name for name, hit in found.items() if hit} == {
        "sqlty-lsp",
        "sqlty-cli",
        "sqlty-ext",
        "python",
        "docs",
        *ENGINE,
        "sqlty-wasm",
        "sqlty-ffi",
        "go",
        "vscode",
        "site",
        "playground",
        "fuzz",
    }
    assert not any(ci_changes.affected(["rust/Cargo.lock"], set()).values())


def test_a_lock_change_is_read_against_the_base(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch
) -> None:
    def git(*args: str) -> None:
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args], cwd=tmp_path, check=True, capture_output=True)

    lock = tmp_path / "rust" / "Cargo.lock"
    lock.parent.mkdir()
    lock.write_text(LOCK)
    git("init", "-q")
    git("commit", "-qm", "base", "--allow-empty")
    git("add", "-A")
    git("commit", "-qm", "lock")
    lock.write_text(LOCK.replace('"0.1.4"', '"0.1.5"'))
    git("commit", "-qam", "bump")
    monkeypatch.setattr(ci_changes, "ROOT", tmp_path)
    output = tmp_path / "output"
    monkeypatch.setenv("GITHUB_OUTPUT", str(output))

    def ran(base: str) -> dict[str, str]:
        output.write_text("")
        ci_changes.main([base])
        return dict(line.split("=", 1) for line in output.read_text().splitlines())

    lines = ran("HEAD~1")
    assert lines["crates"].split() == ["sqlty-cli", "sqlty-ffi", "sqlty-lsp", "sqlty-wasm"]
    assert (lines["vscode"], lines["compat"]) == ("true", "false")
    lines = ran("HEAD~2")
    assert lines["crates"].split() == [name for name in CRATES if name != "sqlty-ext"]


def test_lint_builds_what_the_hooks_of_the_changed_files_need() -> None:
    import tomllib

    import yaml

    hooks = {
        hook["id"]: hook
        for repo in tomllib.loads((ROOT / "prek.toml").read_text())["repos"]
        for hook in repo["hooks"]
    }
    lint = yaml.safe_load((ROOT / ".github" / "workflows" / "tests.yml").read_text())["jobs"]["lint"]
    [step] = [step for step in lint["steps"] if step.get("id") == "needs"]
    assert f"extension=$(has '{hooks['sqlty-check-examples']['files']}')" in step["run"]
    assert f"extension=$(has '{hooks['sqlty-rewrite-examples']['files']}')" in step["run"]
    assert f"node=$(has '{hooks['vscode-check']['files']}')" in step["run"]


@pytest.mark.parametrize(("changed", "every_file"), [("prek.toml", True), ("README.md", False)])
def test_lint_checks_every_file_when_a_hook_changes(
    tmp_path: Path, changed: str, every_file: bool
) -> None:
    import yaml

    def git(*args: str) -> None:
        subprocess.run(["git", "-c", "user.name=t", "-c", "user.email=t@t", *args], cwd=tmp_path, check=True, capture_output=True)

    git("init", "-q")
    git("commit", "-qm", "base", "--allow-empty")
    git("tag", "base")
    (tmp_path / changed).touch()
    git("add", changed)
    git("commit", "-qm", "change")
    lint = yaml.safe_load((ROOT / ".github" / "workflows" / "tests.yml").read_text())["jobs"]["lint"]
    [step] = [step for step in lint["steps"] if step.get("id") == "needs"]
    output = tmp_path / "output"
    env = {**os.environ, "BASE": "base", "GITHUB_OUTPUT": str(output)}
    subprocess.run(["bash", "-e", "-c", step["run"]], cwd=tmp_path, env=env, check=True)
    assert ("range=--all-files" in output.read_text().splitlines()) == every_file


# fmt: off
@pytest.mark.parametrize(("event", "head", "draft", "expected"), [
    ("pull_request", "fix", "true", set()),
    ("pull_request", "fix", "false", {"fidelity", "bench"}),
    ("pull_request", "mergify/merge-queue/x", "true", {"fidelity", "bench"}),
    ("push", "", "", {"bench"}),
    ("schedule", "", "", {"fidelity", "bench"}),
])
# fmt: on
def test_a_pull_request_meets_the_servers_and_the_budget_before_the_queue(
    tmp_path: Path, event: str, head: str, draft: str, expected: set[str]
) -> None:
    import yaml

    jobs = yaml.safe_load((ROOT / ".github" / "workflows" / "tests.yml").read_text())["jobs"]
    [step] = [step for step in jobs["changes"]["steps"] if step.get("id") == "lane"]
    output = tmp_path / "output"
    env = {**os.environ, "EVENT": event, "HEAD": head, "DRAFT": draft, "GITHUB_OUTPUT": str(output)}
    subprocess.run(["bash", "-e", "-c", step["run"]], env=env, check=True)
    outputs = {
        **dict.fromkeys(ci_changes.PACKAGES, "true"),
        **dict(line.split("=") for line in output.read_text().splitlines()),
    }

    def runs(job: str) -> bool:
        clauses = [clause.strip(" ()").split(" || ") for clause in jobs[job]["if"].split("&&")]
        return all(any(map(holds, clause)) for clause in clauses)

    def holds(term: str) -> bool:
        name, operator, value = term.split()
        actual = outputs[name.removeprefix("needs.changes.outputs.")]
        return (actual == value.strip("'")) == (operator == "==")

    assert {job for job in ("fidelity", "bench") if runs(job)} == expected


def test_the_coverage_workspace_build_leaves_out_the_extension() -> None:
    import tomllib

    package = tomllib.loads((ROOT / "rust" / "crates" / "sqlty-ext" / "Cargo.toml").read_text())["package"]["name"]
    assert f"workspace=(--workspace --exclude {package})" in (ROOT / "scripts" / "coverage.sh").read_text()
