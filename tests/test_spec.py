from __future__ import annotations

import importlib.util
import shutil
import sys
from pathlib import Path
from types import ModuleType

import pytest

ROOT = Path(__file__).resolve().parent.parent


def _check_spec() -> ModuleType:
    spec = importlib.util.spec_from_file_location("check_spec", ROOT / "scripts" / "check_spec.py")
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def test_the_specification_is_consistent() -> None:
    assert _check_spec().problems() == []


# fmt: off
@pytest.mark.parametrize(("old", "new", "problem"), [
    ("r[core.engine]\n", "r[core.purpose]\n", "r[core.purpose] is defined 2 times"),
    ("r[core.engine]\n", "r[core.engine] \n", "not a requirement identifier: 'r[core.engine] '"),
    ("Verified by: tests/mdtest/check/no_markers.md\n", "Verified by: tests/mdtest/check/gone.md\n", "cites tests/mdtest/check/gone.md, which does not exist"),
    ("Verified by: tests/mdtest/check/no_markers.md\n", "Verified by: ,\n", "cites '', which is not a path in the repository"),
    ("Verified by: tests/mdtest/check/no_markers.md\n", "Verified by: ../outside\n", "cites '../outside', which is not a path in the repository"),
    ("Verified by: tests/mdtest/check/no_markers.md\n", "Verified by: tests::test_x\n", "cites test test_x in tests, which is not a file"),
    ("tests/test_threads.py::test_free_threaded_build_runs_threads_in_parallel", "tests/test_threads.py::test_gone", "cites test test_gone, which tests/test_threads.py does not define"),
    ("Verified by: tests/mdtest/check/no_markers.md\n", "", "r[hosts.python.marker.no-marker] has neither `Verified by:` nor a status"),
    ("Verified by: tests/mdtest/check/no_markers.md\n", "Verified by: tests/mdtest/check/no_markers.md\nStatus: someday\n", "has an unknown status: Status: someday"),
    ("Verified by: tests/mdtest/check/no_markers.md\n", "Verified by: tests/mdtest/check/no_markers.md\nStatus: divergent (D99)\n", "D99 is cited but not listed in divergences.md"),
    ("# Divergences\n", "# Divergences\n\n## D98. Gone\n", "D98 is listed but no requirement cites it"),
    ("`r[core.no-exec]`", "`r[core.gone]`", "r[core.gone] is cited but not defined"),
    ("`respect-gitignore`", "`respect`", "r[config.keys] does not name the configuration key `respect-gitignore`"),
    ("`skill`, `server`", "`server`", "r[cli.commands] does not name the CLI command `skill`"),
    ("`tokens`,", "", "r[hosts.wasm.protocol] does not name the WebAssembly operation `tokens`"),
    ("`suppression` or `internal`", "`internal`", "r[diagnostics.rules.groups] does not name the rule group `suppression`"),
    ("r[config.keys]\n", "r[config.all-keys]\n", "r[config.keys] is missing: it lists every configuration key"),
])
# fmt: on
def test_problems_are_reported(tmp_path: Path, old: str, new: str, problem: str) -> None:
    spec = tmp_path / "spec"
    shutil.copytree(ROOT / "spec", spec)
    edited = [path for path in sorted(spec.rglob("*.md")) if old in path.read_text(encoding="utf-8")]
    assert edited, old
    path = edited[0]
    path.write_text(path.read_text(encoding="utf-8").replace(old, new, 1), encoding="utf-8")
    assert any(problem in found for found in _check_spec().problems(ROOT, spec))


# fmt: off
@pytest.mark.parametrize(("cites", "shipped"), [
    ("`r[core.no-exec]` and `r[cli.commands]`", True),
    ("`r[core.no-exec]` and `r[core.inputs]`", False),
    ("`r[core.no-exec]` and `r[core.engine]`", False),
    ("`r[core.no-exec]` and `r[core.gone]`", False),
    ("no requirement", False),
])
# fmt: on
def test_a_plan_whose_requirements_all_hold_is_shipped(
    tmp_path: Path, cites: str, shipped: bool
) -> None:
    check = _check_spec()
    (tmp_path / "plans").mkdir()
    (tmp_path / "plans" / "2026-12-12-x.md").write_text(f"# X\n\nSpecifies {cites}.\n")
    (tmp_path / check.FUTURE).write_text("# Future\n\n`r[core.no-exec]`\n")
    found = {
        requirement.identifier: requirement
        for path in sorted((ROOT / "spec").rglob("*.md"))
        for requirement in check.requirements(path, path.name)[0]
    }
    assert [p.split(":")[0] for p in check.shipped_plans(found, tmp_path)] == (
        ["plans/2026-12-12-x.md"] if shipped else []
    )
