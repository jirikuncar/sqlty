from __future__ import annotations

import os
from pathlib import Path

import pytest

from sqlty import _core


def nearest_table(directory: Path) -> tuple[dict, Path | None]:
    found = _core.find_config(directory.resolve())
    return (found[0], found[2].parent) if found else ({}, None)


def test_packaging_only_pyprojects_inherit_the_nearest_table(tmp_path):
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\ndialect = "mysql"\n')
    leaves = []
    for a in range(2):
        (tmp_path / f"a{a}").mkdir()
        (tmp_path / f"a{a}" / "pyproject.toml").write_text('[project]\nname = "pkg"\n')
        for c in range(5):
            leaf = tmp_path / f"a{a}" / f"c{c}"
            leaf.mkdir()
            (leaf / "pyproject.toml").write_text('[project]\nname = "pkg"\n')
            leaves.append(leaf)

    found = [nearest_table(leaf) for leaf in leaves]

    assert all(config["dialect"] == "mysql" for config, _ in found)
    assert {root for _, root in found} == {tmp_path}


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


def test_nearest_sqlty_table_wins(tmp_path):
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\ndialect = "mysql"\n')
    pkg = tmp_path / "pkg"
    pkg.mkdir()
    (pkg / "pyproject.toml").write_text('[tool.sqlty]\ndialect = "sqlite"\n')
    config, config_dir = nearest_table(pkg)
    assert (config["dialect"], config_dir) == ("sqlite", pkg.resolve())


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


@pytest.mark.parametrize(
    ("name", "text"),
    [
        ("sqlty.toml", "bogus = 1\n"),
        ("pyproject.toml", '[tool.sqlty]\ndialect = "mysql"\nbogus = 1\n'),
    ],
)
def test_unknown_key_names_the_file(tmp_path: Path, name: str, text: str) -> None:
    (tmp_path / name).write_text(text)

    with pytest.raises(ValueError, match=rf"{name.replace('.', r'\.')}: unknown key 'bogus'"):
        nearest_table(tmp_path)


# fmt: off
@pytest.mark.parametrize(
    ("bad", "good", "message"),
    [
        ("[tool.sqlty.rules]\nnope = 'warn'\n", "[tool.sqlty.rules]\nselect-star = 'warn'\n", "unknown rule 'nope'"),
        ("[tool.sqlty.rules.missing-lock-timeout]\nmax = 'soon'\n", "[tool.sqlty.rules.missing-lock-timeout]\nmax = '2s'\n", "invalid max 'soon' for rule 'missing-lock-timeout'"),
        ("[tool.sqlty.rules.missing-lock-timeout]\nseverity = 'loud'\n", "[tool.sqlty.rules.missing-lock-timeout]\nseverity = 'warn'\n", "invalid severity 'loud' for rule 'missing-lock-timeout'"),
        ("[[tool.sqlty.functions]]\nimport_path = 'a.b'\nquery-param = 'q'\n", "[[tool.sqlty.functions]]\nimport-path = 'a.b'\nquery-param = 'q'\n", "did you mean 'import-path'?"),
        ("[tool.sqlty]\ntypes = 'DATE'\n", "[tool.sqlty.types]\nDATE = 'datetime.date'\n", "types must be a table"),
        ("[tool.sqlty.types]\nDATE = 'list['\n", "[tool.sqlty.types]\nDATE = 'list[int]'\n", "is not a Python type expression"),
        ("[tool.sqlty]\nmax-query-variants = true\n", "[tool.sqlty]\nmax-query-variants = 8\n", "max-query-variants must be a positive integer"),
        ("[tool.sqlty]\nimport-style = 1\n", "[tool.sqlty]\nimport-style = 'import sqlty'\n", "import-style must be a string"),
        ("[tool.sqlty]\nschema = [1]\n", "[tool.sqlty]\nschema = ['a.sql']\n", "schema must be a path or a list of paths"),
    ],
    ids=["rule", "max", "severity", "snake-case-key", "types", "type-expression", "variants", "import-style", "schema"],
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


def test_exclude_settings_are_loaded(tmp_path):
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nexclude = ["a"]\nextend-exclude = ["b"]\n'
    )

    config, _ = nearest_table(tmp_path)

    assert (config["exclude"], config["extend-exclude"]) == (["a"], ["b"])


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


def test_incomplete_function_entries_are_skipped(tmp_path: Path) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nfunctions = ["junk", {import-path = "db.run"},'
        ' {import-path = "db.ok", query-param = "q"}]\n'
    )
    table, skipped, _ = _core.find_config(tmp_path.resolve())
    assert table["functions"] == [{"import-path": "db.ok", "query-param": "q"}]
    assert len(skipped) == 2


def test_extend_applies_a_package_config_on_top_of_another(tmp_path: Path) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\ndialect = "mysql"\nschema = ["db/*.sql"]\nqueries = "sql"\n'
        "functions = [{ import-path = 'db.run', query-param = 'q' }]\n"
        '[tool.sqlty.rules]\nselect-star = "ignore"\nstale-type = "warn"\n'
        '[tool.sqlty.types]\nDATE = "str"\n'
    )
    pkg = tmp_path / "packages" / "billing"
    pkg.mkdir(parents=True)
    (pkg / "sqlty.toml").write_text(
        'extend = "../../pyproject.toml"\n'
        "functions = [{ import-path = 'billing.run', query-param = 'sql' }]\n"
        '[rules]\nstale-type = "error"\n[types]\nUUID = "str"\n'
    )

    assert nearest_table(pkg / "src") == (
        {
            "dialect": "mysql",
            "schema": ["../../db/*.sql"],
            "queries": ["../../sql"],
            "functions": [{"import-path": "billing.run", "query-param": "sql"}],
            "rules": {"select-star": "ignore", "stale-type": "error"},
            "types": {"DATE": "str", "UUID": "str"},
        },
        pkg.resolve(),
    )

    (pkg / "sqlty.toml").write_text('extend = "../../pyproject.toml"\nschema = "local.sql"\n')
    assert nearest_table(pkg)[0]["schema"] == "local.sql"


def test_extend_merges_databases_by_name_and_rebases_their_paths(tmp_path: Path) -> None:
    (tmp_path / "sqlty.toml").write_text(
        '[databases.a]\nschema = "a.sql"\ninclude = ["x"]\n[databases.b]\ndialect = "mysql"\n'
    )
    (tmp_path / "pkg").mkdir()
    (tmp_path / "pkg" / "sqlty.toml").write_text(
        'extend = "../sqlty.toml"\n[databases.b]\nqueries = "sql"\n'
    )

    assert nearest_table(tmp_path / "pkg")[0] == {
        "databases": {
            "a": {"schema": ["../a.sql"], "include": ["x"], "exclude": []},
            "b": {"queries": "sql", "include": [], "exclude": []},
        }
    }


def test_extend_follows_a_chain_and_rereads_an_edited_base(tmp_path: Path) -> None:
    base = tmp_path / "base.toml"
    base.write_text('dialect = "sqlite"\n')
    (tmp_path / "mid.toml").write_text('extend = "base.toml"\nimport-style = "import sqlty"\n')
    (tmp_path / "sqlty.toml").write_text('extend = "mid.toml"\n')

    assert nearest_table(tmp_path)[0] == {"dialect": "sqlite", "import-style": "import sqlty"}

    base.write_text('dialect = "mysql"\n')
    stat = base.stat()
    os.utime(base, ns=(stat.st_atime_ns, stat.st_mtime_ns + 1_000_000_000))
    assert nearest_table(tmp_path)[0]["dialect"] == "mysql"


# fmt: off
@pytest.mark.parametrize(
    ("files", "valid", "message"),
    [
        ({"sqlty.toml": 'extend = "missing.toml"\n'}, {"sqlty.toml": 'extend = "a.toml"\n', "a.toml": ""}, "config file does not exist"),
        ({"sqlty.toml": 'extend = "sqlty.toml"\n'}, {"sqlty.toml": 'extend = "a.toml"\n', "a.toml": ""}, "extends itself in a cycle"),
        ({"sqlty.toml": 'extend = "a.toml"\n', "a.toml": 'extend = "sqlty.toml"\n'}, {"sqlty.toml": 'extend = "a.toml"\n', "a.toml": 'extend = "b.toml"\n', "b.toml": ""}, "extends itself in a cycle"),
        ({"sqlty.toml": "extend = 1\n"}, {"sqlty.toml": 'extend = "a.toml"\n', "a.toml": ""}, "extend must be a string"),
        ({"sqlty.toml": 'extend = "a.toml"\n', "a.toml": "bogus = 1\n"}, {"sqlty.toml": 'extend = "a.toml"\n', "a.toml": "preview = true\n"}, "unknown key 'bogus'"),
    ],
)
# fmt: on
def test_invalid_extend_is_an_error(tmp_path: Path, files: dict[str, str], valid: dict[str, str], message: str) -> None:
    for name, directory in (("valid", valid), ("invalid", files)):
        (tmp_path / name).mkdir()
        for file, content in directory.items():
            (tmp_path / name / file).write_text(content)

    assert nearest_table(tmp_path / "valid")[1] == (tmp_path / "valid").resolve()
    with pytest.raises(ValueError, match=message):
        nearest_table(tmp_path / "invalid")
