from __future__ import annotations

import importlib.util
import sys
from pathlib import Path
from typing import Any

import pytest

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "check_host_code", ROOT / "scripts" / "check_host_code.py"
)
assert spec is not None and spec.loader is not None
check_host_code: Any = importlib.util.module_from_spec(spec)
sys.modules["check_host_code"] = check_host_code
spec.loader.exec_module(check_host_code)


# fmt: off
CASES = [
    ("go/sqlty.go", "go"),
    ("go/analyzer/types.go", "go/analyzer"),
    ("npm/eslint-plugin/drivers/x.js", "npm/eslint-plugin"),
    ("editors/vscode/src/web/config.ts", "editors/vscode"),
    ("docs/assets/playground/go.js", "docs/assets/playground"),
    ("go/analyzer/analyzer_test.go", None),
    ("go/analyzer/testdata/clean/clean.go", None),
    ("go/example/users/users.go", None),
    ("npm/eslint-plugin/test/plugin.test.js", None),
    ("npm/wasm/index.d.ts", None),
    ("editors/vscode/src/test/unit/vscode.ts", None),
    ("editors/vscode/scripts/demo.js", None),
    ("tests/go.test.mjs", None),
    ("rust/crates/sqlty-wasm/src/lib.rs", None),
]
# fmt: on


@pytest.mark.parametrize(("path", "package"), CASES)
def test_counted_package(path: str, package: str | None) -> None:
    counted = bool(check_host_code.HOSTS.match(path)) and not check_host_code.SKIPPED.search(path)
    assert (check_host_code.package(path) if counted else None) == package


def test_a_baseline_may_not_rise_above_main() -> None:
    main = {"go/analyzer": 10, "npm/wasm": 5}
    assert check_host_code.raised({"go/analyzer": 9, "npm/wasm": 5}, main) == []
    assert check_host_code.raised({"go/analyzer": 6, "npm/wasm": 5, "go/new": 3}, main) == []
    assert check_host_code.raised({"go/analyzer": 11, "npm/wasm": 4, "go/new": 1}, main) == [
        "go/analyzer: 11 lines allowed, 10 on main.",
        "16 lines allowed, 15 on main.",
    ]
