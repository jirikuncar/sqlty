from __future__ import annotations

import importlib.util
import os
import sys
from pathlib import Path
from types import ModuleType

import pytest

ROOT = Path(__file__).resolve().parent.parent
DSN = os.environ.get("SQLTY_COCKROACHDB_DSN")

pytestmark = pytest.mark.skipif(
    DSN is None, reason="needs a CockroachDB server (SQLTY_COCKROACHDB_DSN)"
)


def _script(path: str) -> ModuleType:
    spec = importlib.util.spec_from_file_location(Path(path).stem, ROOT / path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def test_function_catalog_is_current() -> None:
    assert DSN is not None
    script = _script("scripts/generate_function_catalog.py")
    text = script.render("cockroachdb", script.COCKROACHDB_DOCS, *script.cockroachdb_catalog(DSN))
    assert (script.OUTPUT / "cockroachdb.txt").read_text() == text, (
        "run `uv run python scripts/generate_function_catalog.py cockroachdb`"
    )


def test_generated_rules_are_current() -> None:
    assert DSN is not None
    for output, text in _script("scripts/generate_cockroachdb_rules.py").generate(DSN).items():
        assert output.read_text() == text, (
            "run `uv run python scripts/generate_cockroachdb_rules.py`"
        )
