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
    ("Verified by: tests/mdtest/check/no_markers.md\n", "Verified by: tests/mdtest/check/gone.md\n", "cites tests/mdtest/check/gone.md, which does not exist"),
    ("tests/test_threads.py::test_free_threaded_build_runs_threads_in_parallel", "tests/test_threads.py::test_gone", "cites test test_gone, which tests/test_threads.py does not define"),
    ("Verified by: tests/mdtest/check/no_markers.md\n", "", "r[python.marker.no-marker] has neither `Verified by:` nor a status"),
    ("Status: divergent (D1)\n", "Status: someday\n", "has an unknown status: Status: someday"),
    ("Status: divergent (D1)\n", "Status: divergent (D99)\n", "D99 is cited but not listed in divergences.md"),
    ("Status: divergent (D1)\n", "", "D1 is listed but no requirement cites it"),
    ("`r[core.no-exec]`", "`r[core.gone]`", "r[core.gone] is cited but not defined"),
    ("`respect-gitignore`", "`respect`", "configuration.md: configuration key `respect-gitignore` is not specified"),
    ("`skill`, `server`", "`server`", "surfaces.md: CLI command `skill` is not specified"),
    ("`tokens`,", "", "hosts.md: WebAssembly operation `tokens` is not specified"),
    ("`suppression` or `internal`", "`internal`", "diagnostics.md: rule group `suppression` is not specified"),
])
# fmt: on
def test_problems_are_reported(tmp_path: Path, old: str, new: str, problem: str) -> None:
    spec = tmp_path / "spec"
    shutil.copytree(ROOT / "spec", spec)
    edited = [path for path in spec.glob("*.md") if old in path.read_text(encoding="utf-8")]
    assert edited, old
    path = edited[0]
    path.write_text(path.read_text(encoding="utf-8").replace(old, new, 1), encoding="utf-8")
    assert any(problem in found for found in _check_spec().problems(ROOT, spec))
