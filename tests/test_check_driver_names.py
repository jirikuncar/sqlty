from __future__ import annotations

import importlib.util
import sys
from pathlib import Path
from typing import Any

ROOT = Path(__file__).resolve().parent.parent
spec = importlib.util.spec_from_file_location(
    "check_driver_names", ROOT / "scripts" / "check_driver_names.py"
)
assert spec is not None and spec.loader is not None
check_driver_names: Any = importlib.util.module_from_spec(spec)
sys.modules["check_driver_names"] = check_driver_names
spec.loader.exec_module(check_driver_names)


def test_names_are_packages_and_the_qualified_ones_under_them() -> None:
    found = check_driver_names.names()
    assert {"asyncpg.BitString", "psycopg.types.range.Range", "psycopg.Connection"} <= found
    assert {"django.db.connection", "sqlalchemy.text", "sqlty.drivers.psycopg.execute"} <= found
    assert {"asyncpg", "psycopg", "mysql2"} <= found
    assert not {"postgres", "datetime.date", "int", "str"} & found


def test_a_quoted_name_outside_tests_and_definitions_is_reported(tmp_path: Path) -> None:
    files = {
        "rust/crates/a/src/lib.rs": 'const P: &str = "asyncpg.Point";\nlet x = asyncpg.Point;\n',
        "rust/crates/a/src/re.rs": (
            'let r = r"^import[ \\t]+asyncpg\\b";\nlet s = "my_asyncpg.Pointer asyncpg-x";\n'
            '#[cfg(test)]\nconst P: &str = "asyncpg.Point";\n'
        ),
        "rust/crates/a/src/doc.rs": '/// `"asyncpg.Point"` for a point.\n',
        "rust/crates/a/tests/t.rs": 'const P: &str = "asyncpg.Point";\n',
        "rust/crates/sqlty-drivers/src/lib.rs": 'const P: &str = "asyncpg.Point";\n',
        "go/analyzer/a.go": 'const p = "asyncpgx.Point"\n',
    }
    for name, text in files.items():
        (tmp_path / name).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / name).write_text(text)
    assert list(check_driver_names.spelled({"asyncpg.Point", "asyncpg"}, tmp_path)) == [
        "rust/crates/a/src/lib.rs:1: asyncpg.Point belongs in its driver definition",
        "rust/crates/a/src/re.rs:1: asyncpg belongs in its driver definition",
    ]


def test_the_repository_spells_no_driver_name_outside_its_definition() -> None:
    assert list(check_driver_names.spelled(check_driver_names.names())) == []
