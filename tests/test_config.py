from __future__ import annotations

import os
from pathlib import Path

import pytest

from sqlty import _core


def nearest_table(directory: Path) -> tuple[dict, Path | None]:
    found = _core.find_config(directory.resolve())
    return (found[0], found[2].parent) if found else ({}, None)


def test_edited_pyproject_is_reread(tmp_path):
    pyproject = tmp_path / "pyproject.toml"
    pyproject.write_text('[tool.sqlty]\ndialect = "mysql"\n')
    assert nearest_table(tmp_path)[0]["dialect"] == "mysql"

    pyproject.write_text('[tool.sqlty]\ndialect = "sqlite"\n')
    stat = pyproject.stat()
    os.utime(pyproject, ns=(stat.st_atime_ns, stat.st_mtime_ns + 1_000_000_000))

    assert nearest_table(tmp_path)[0]["dialect"] == "sqlite"


def test_returned_config_is_not_shared(tmp_path):
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty.rules]\nselect-star = "ignore"\n')
    first, _ = nearest_table(tmp_path)
    first["rules"]["select-star"] = "error"
    assert nearest_table(tmp_path)[0]["rules"] == {"select-star": "ignore"}


def test_sqlty_toml_wins_over_pyproject_in_its_directory(tmp_path: Path) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\ndialect = "mysql"\n')
    pkg = tmp_path / "pkg"
    pkg.mkdir()
    (pkg / "pyproject.toml").write_text('[tool.sqlty]\ndialect = "postgres"\n')
    (pkg / "sqlty.toml").write_text('dialect = "sqlite"\n[rules]\nselect-star = "ignore"\n')

    config, config_dir = nearest_table(pkg)
    assert (config, config_dir) == (
        {"dialect": "sqlite", "rules": {"select-star": "ignore"}},
        pkg.resolve(),
    )

    (tmp_path / "sqlty.toml").write_text("")
    assert nearest_table(tmp_path) == ({}, tmp_path.resolve())


def test_cargo_toml_metadata_table_is_read(tmp_path: Path) -> None:
    (tmp_path / "Cargo.toml").write_text(
        '[package]\nname = "app"\n\n[package.metadata.sqlty]\ndialect = "sqlite"\n'
        '[package.metadata.sqlty.rules]\nselect-star = "ignore"\n'
    )
    crate = tmp_path / "crate"
    crate.mkdir()
    (crate / "Cargo.toml").write_text(
        '[package]\nname = "crate"\n[package.metadata.docs]\nall = true\n'
    )

    assert nearest_table(crate) == (
        {"dialect": "sqlite", "rules": {"select-star": "ignore"}},
        tmp_path.resolve(),
    )

    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\ndialect = "mysql"\n')
    assert nearest_table(crate)[0] == {"dialect": "mysql"}

    (crate / "Cargo.toml").write_text("[package.metadata.sqlty]\nbogus = 1\n")
    with pytest.raises(ValueError, match=r"Cargo\.toml: unknown key 'bogus'"):
        nearest_table(crate)


def test_cargo_workspace_metadata_table_is_read(tmp_path: Path) -> None:
    (tmp_path / "Cargo.toml").write_text(
        '[workspace]\nmembers = ["crate"]\n\n[workspace.metadata.sqlty]\ndialect = "sqlite"\n'
    )
    crate = tmp_path / "crate"
    crate.mkdir()
    (crate / "Cargo.toml").write_text('[package]\nname = "crate"\n')

    assert nearest_table(crate) == ({"dialect": "sqlite"}, tmp_path.resolve())

    (crate / "Cargo.toml").write_text('[package.metadata.sqlty]\ndialect = "mysql"\n')
    assert nearest_table(crate) == ({"dialect": "mysql"}, crate.resolve())

    (tmp_path / "Cargo.toml").write_text(
        '[package.metadata.sqlty]\ndialect = "postgres"\n[workspace.metadata.sqlty]\ndialect = "sqlite"\n'
    )
    assert nearest_table(tmp_path)[0] == {"dialect": "postgres"}


# fmt: off
@pytest.mark.parametrize(
    ("bad", "good", "message"),
    [
        ("[[tool.sqlty.functions]]\nimport_path = 'a.b'\nquery-param = 'q'\n", "[[tool.sqlty.functions]]\nimport-path = 'a.b'\nquery-param = 'q'\n", "did you mean 'import-path'?"),
        ("[tool.sqlty.types]\nDATE = 'list['\n", "[tool.sqlty.types]\nDATE = 'list[int]'\n", "is not a Python type expression"),
        ("[tool.sqlty]\nimport-style = 1\n", "[tool.sqlty]\nimport-style = 'import sqlty'\n", "import-style must be a string"),
    ],
    ids=["snake-case-key", "type-expression", "import-style"],
)
# fmt: on
def test_invalid_settings_reach_the_core(tmp_path, bad, good, message):
    (tmp_path / "good").mkdir()
    (tmp_path / "bad").mkdir()
    (tmp_path / "good" / "pyproject.toml").write_text(good)
    (tmp_path / "bad" / "pyproject.toml").write_text(bad)

    assert nearest_table(tmp_path / "good")[0]
    with pytest.raises(ValueError, match=message):
        nearest_table(tmp_path / "bad")




def test_values_only_the_cli_checks_are_loaded_as_written(tmp_path: Path) -> None:
    (tmp_path / "pyproject.toml").write_text("[tool.sqlty]\nuntyped = [1.5, 1979-05-27]\n")

    config, _ = nearest_table(tmp_path)

    assert config["untyped"] == [1.5, "1979-05-27"]


# fmt: off
@pytest.mark.parametrize(("table", "message"), [
    ({"import-style": ("a", 1.5)}, "import-style must be a string"),
    ({"dialect": None}, "unknown dialect 'None'"),
], ids=["import-style", "dialect-none"])
# fmt: on
def test_values_of_a_parsed_table_are_validated(table, message) -> None:
    with pytest.raises(ValueError, match=message):
        _core.validate_config(table, "pyproject.toml")
    _core.validate_config({"dialect": "PostgreSQL"}, "pyproject.toml")


# fmt: off
@pytest.mark.parametrize(("content", "message"), [
    (b"[tool.sqlty\n", r"pyproject\.toml"),
    (b"[tool.sqlty]\ndialect = '\xff'\n", r"pyproject.toml: invalid utf-8"),
], ids=["unreadable", "not-utf8"])
# fmt: on
def test_broken_pyproject_is_reported_as_a_syntax_error(tmp_path: Path, content: bytes, message: str) -> None:
    (tmp_path / "pyproject.toml").write_bytes(content)
    with pytest.raises(_core.ConfigSyntaxError, match=message):
        _core.find_config(tmp_path.resolve())


def test_tables_keep_their_value_types(tmp_path: Path) -> None:
    table = {"preview": True, "max-query-variants": 8, "rules": {"select-star": "ignore"}}
    _core.validate_config(table, "x")
    (tmp_path / "sqlty.toml").write_text(
        'preview = true\nmax-query-variants = 8\nrules = { select-star = "ignore" }\n'
    )
    config, _ = nearest_table(tmp_path)
    assert config == {"preview": True, "max-query-variants": 8, "rules": {"select-star": "ignore"}}
