from __future__ import annotations

import importlib.util
import sys
from pathlib import Path
from types import ModuleType

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "scripts"))


def _script(path: str) -> ModuleType:
    spec = importlib.util.spec_from_file_location(Path(path).stem, ROOT / path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def test_function_catalog_is_current(cockroachdb_dsn: str) -> None:
    script = _script("scripts/generate_function_catalog.py")
    text = script.render(
        "cockroachdb", script.COCKROACHDB_DOCS, *script.cockroachdb_catalog(cockroachdb_dsn)
    )
    assert (script.OUTPUT / "cockroachdb.txt").read_text() == text, (
        "run `uv run python scripts/generate_function_catalog.py cockroachdb`"
    )


def test_generated_rules_are_current(cockroachdb_dsn: str) -> None:
    for output, text in (
        _script("scripts/generate_cockroachdb_rules.py").generate(cockroachdb_dsn).items()
    ):
        assert output.read_text() == text, (
            "run `uv run python scripts/generate_cockroachdb_rules.py`"
        )
