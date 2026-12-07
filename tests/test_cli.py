from __future__ import annotations

import codecs
import contextlib
import io
import json
import logging
import os
import re
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

import pytest

import sqlty
from tests._core_views import RULES, main


def test_cli_rewrite_untyped(tmp_path, monkeypatch):
    source = 'q = "--sql\\nSELECT x, y FROM pairs"\n'
    sentinel = 'from sqlty import SQL\nfrom sqlty import UNTYPED\nq = SQL[UNTYPED]("--sql\\nSELECT x, y FROM pairs")\n'
    target = tmp_path / "q.py"
    monkeypatch.chdir(tmp_path)

    def rewrite(config: str, *flags: str) -> str:
        (tmp_path / "pyproject.toml").write_text(f"[tool.sqlty]\n{config}")
        target.write_text(source)
        main(["rewrite", *flags, str(tmp_path)])
        return target.read_text()

    assert rewrite("") == source
    assert rewrite('untyped = "sentinel"\n') == sentinel
    assert rewrite("", "--untyped", "sentinel") == sentinel
    assert rewrite('untyped = "sentinel"\n', "--untyped", "skip") == source
    with pytest.raises(SystemExit):
        main(["rewrite", "--untyped", "bogus", str(tmp_path)])


def test_each_file_uses_its_nearest_config(tmp_path, monkeypatch, capsys) -> None:
    source = 'q = "--sql\\nSELECT id FROM users"\n'
    for name, config in (("a", 'schema = "schema.sql"'), ("b", 'import-style = "import sqlty"')):
        (tmp_path / name).mkdir()
        (tmp_path / name / "pyproject.toml").write_text(f"[tool.sqlty]\n{config}\n")
        (tmp_path / name / "q.py").write_text(
            source.replace("id FROM", "id::INTEGER FROM", 1) if name == "b" else source
        )
    (tmp_path / "a" / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL);")
    monkeypatch.chdir(tmp_path)

    main(["rewrite", "b", "a"])

    assert (tmp_path / "a" / "q.py").read_text() == (
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT id FROM users")\n'
    )
    assert (tmp_path / "b" / "q.py").read_text() == (
        'import sqlty\nq = sqlty.SQL[tuple[int]]("--sql\\nSELECT id::INTEGER FROM users")\n'
    )
    main(["check", "a", "b"])
    assert capsys.readouterr().out == ""


@pytest.mark.parametrize(("flag", "expected"), [(None, "mysql"), ("postgres", "postgres")])
def test_dialect_flag_overrides_config(tmp_path, flag, expected) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\ndialect = "mysql"\n')
    flags = ["--dialect", flag] if flag else []

    assert _settings(tmp_path / "q.py", *flags)["dialect"] == expected


def test_check_fix_writes_fixes_and_reports_the_rest(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text(
        "CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL);"
    )
    (tmp_path / "q.py").write_text(
        "from sqlty import SQL\n"
        'stale = SQL[tuple[str]]("--sql\\nSELECT id FROM users")\n'
        'star = SQL[tuple[int, str]]("--sql\\nSELECT * FROM users")\n'
        'new = "--sql\\nSELECT name FROM users"\n'
        'bad = "--sql SELECT id FROM users"\n'
        'dynamic = f"--sql\\nSELECT {column} FROM users"\n'
    )
    monkeypatch.chdir(tmp_path)

    main(["check", "--fix", "."])

    assert (tmp_path / "q.py").read_text() == (
        "from sqlty import SQL\n"
        'stale = SQL[tuple[int]]("--sql\\nSELECT id FROM users")\n'
        'star = SQL[tuple[int, str]]("--sql\\nSELECT id::INT, name::TEXT FROM users")\n'
        'new = SQL[tuple[str]]("--sql\\nSELECT name FROM users")\n'
        'bad = SQL[tuple[int]]("--sql\\nSELECT id FROM users")\n'
        'dynamic = f"--sql\\nSELECT {column} FROM users"\n'
    )
    out = capsys.readouterr().out
    assert out.startswith("q.py:6: [fstring-skipped]")
    assert "Fixed 1 file(s)" in out


@pytest.mark.parametrize("threads", ["1", "3"])
def test_runs_on_any_number_of_threads(tmp_path, threads) -> None:
    (tmp_path / "q.py").write_text('q = "--sql\\nSELECT 1"\n')

    code, out, _ = _threaded(["rewrite", "--check", "q.py"], threads, tmp_path)

    assert (code, out) == (1, "Would rewrite q.py\n1 file(s) would be rewritten\n")


@pytest.mark.parametrize(
    "command",
    [
        ["check"],
        ["check", "--statistics"],
        ["check", "--fix"],
        ["rewrite"],
        ["rewrite", "--diff"],
        ["strip"],
    ],
)
def test_threads_do_not_change_the_output(tmp_path, monkeypatch, capsys, command) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL, name TEXT);")
    (tmp_path / "rows.py").write_text(
        "from typing import TypedDict\nclass User(TypedDict):\n    name: str | None\n"
    )
    for n in range(40):
        (tmp_path / f"q{n}.py").write_text(
            "from rows import User\n"
            "from sqlty import SQL\n"
            f'a = SQL[tuple[str]]("--sql\\nSELECT id + {n} FROM users")\n'
            f'b = SQL[User]("--sql\\nSELECT name FROM users WHERE id = {n}")\n'
            'c = "--sql\\nSELECT * FROM users"\n'
            'd = f"--sql\\nSELECT {column} FROM users"\n'
        )
    monkeypatch.chdir(tmp_path)
    files = {path: path.read_text() for path in tmp_path.iterdir()}

    outputs = []
    for threads in ("1", "4"):
        for path, text in files.items():
            path.write_text(text)
        found = _threaded([*command, "."], threads, tmp_path)
        outputs.append((found, sorted(p.read_text() for p in files)))

    assert outputs[0] == outputs[1]
    (_, out, err), written = outputs[0]
    assert out or err or written != sorted(files.values())


# fmt: off
@pytest.mark.parametrize(
    ("files", "argv", "messages"),
    [
        ({"pyproject.toml": "[tool.sqlty]\nuntyped = true\n"}, ["check", "--show-settings", "."], ["untyped must be 'skip' or 'sentinel'"]),
        ({"pyproject.toml": '[tool.sqlty]\nimport-style = "from x import SQL"\n'}, ["check", "--show-settings", "."], ["Unsupported import-style: 'from x import SQL'"]),
        ({"pyproject.toml": "[tool.sqlty]\nbogus = 1\n"}, ["check", "."], ["unknown key 'bogus' in [tool.sqlty]"]),
        ({"pyproject.toml": '[tool.sqlty.rules]\nselect-starr = "error"\n'}, ["check", "."], ["pyproject.toml: unknown rule 'select-starr'", "did you mean 'select-star'?"]),
        ({"pyproject.toml": '[tool.sqlty.rules]\nselect-star = "fatal"\n'}, ["check", "."], ["invalid severity 'fatal' for rule 'select-star'"]),
        ({"pyproject.toml": '[tool.sqlty]\nimport_style = "import sqlty"\n'}, ["rewrite", "."], ["did you mean 'import-style'?"]),
        ({"sqlty.toml": 'untyped = "nope"\n'}, ["check", "."], ["sqlty.toml: untyped must be 'skip' or 'sentinel'"]),
        ({"Cargo.toml": '[package.metadata.sqlty]\nuntyped = "nope"\n'}, ["check", "."], ["Cargo.toml: untyped must be 'skip' or 'sentinel'"]),
        ({"pyproject.toml": '[tool.sqlty]\nrespect-gitignore = "no"\n'}, ["check", "."], ["respect-gitignore must be true or false"]),
        ({"pyproject.toml": '[tool.sqlty]\nformat-command = "ruff format"\n'}, ["check", "."], ["format-command must be a list of strings"]),
        ({"pyproject.toml": '[tool.sqlty]\njson-types = "pydantic"\n'}, ["rewrite", "."], ["json-types must be 'typing.Any', 'typing.TypedDict' or 'sqlty.JSON'"]),
        ({"pyproject.toml": '[tool.sqlty]\nquery-format = "aiosq"\n'}, ["check", "."], ["unknown query-format 'aiosq' (did you mean 'aiosql'?)"]),
    ],
    ids=["untyped", "import-style", "unknown-key", "unknown-rule", "severity", "snake-case-key", "sqlty-toml", "cargo-toml", "gitignore", "format-command", "json-types", "query-format"],
)
# fmt: on
def test_a_bad_config_is_a_clean_error(tmp_path, monkeypatch, capsys, files, argv, messages) -> None:
    for name, text in files.items():
        (tmp_path / name).write_text(text)
    (tmp_path / "q.py").write_text("x = 1\n")
    monkeypatch.chdir(tmp_path)

    code, _, err = _run(argv, capsys)

    assert code == 2
    assert "Traceback" not in err
    for message in messages:
        assert message in err


F_SKIPPED = "q.py:2: [fstring-skipped] f-string with --sql prefix skipped (f-strings cannot be statically rewritten)"
T_SKIPPED = (
    "q.py:3: [tstring-skipped] t-string with --sql prefix skipped (the field {x:i} changes the SQL)"
)


@pytest.mark.parametrize(
    ("config", "flags", "expected"),
    [
        ("", ["--diff"], [F_SKIPPED, T_SKIPPED]),
        ("", ["--check"], [F_SKIPPED, T_SKIPPED]),
        ("", ["-q"], []),
        ('[tool.sqlty.rules]\nfstring-skipped = "ignore"\n', [], [T_SKIPPED]),
    ],
)
def test_rewrite_reports_skipped_strings(tmp_path, monkeypatch, capsys, config, flags, expected):
    (tmp_path / "pyproject.toml").write_text(f"[tool.sqlty]\n{config}")
    (tmp_path / "q.py").write_text(
        'x = 1\na = f"--sql\\nSELECT {x}"\nb = t"--sql\\nSELECT {x:i}"\n'
    )
    monkeypatch.chdir(tmp_path)

    main(["rewrite", *flags, "q.py"])

    out, err = capsys.readouterr()
    assert err.splitlines() == expected
    assert "skipped" not in out


# fmt: off
@pytest.mark.parametrize(
    ("schema", "warning"),
    [
        (
            "CREATE TABLE ok (id INTEGER CHECK (id > 0));\nCREATE TABLE public.bad (id INTEGER DEFAULT %s);",
            "Schema table public.bad could not be parsed; its columns are unknown",
        ),
        (
            "CREATE TABLE ok (id INTEGER);\nCREATE VIEW public.bad (a) AS SELECT id FROM (;",
            "Schema view public.bad could not be parsed; its columns are unknown",
        ),
        (
            "CREATE TABLE ok (id INTEGER NOT NULL, meta TEXT);\n"
            "ALTER TABLE ONLY ok\n    ADD CONSTRAINT pk PRIMARY KEY (id) WITH (fillfactor = 70);\n"
            "ALTER TABLE ONLY ok ALTER COLUMN meta SET STATISTICS 200;\n",
            "Schema statement could not be parsed and is ignored: "
            "ALTER TABLE ONLY ok ADD CONSTRAINT pk PRIMARY KEY (id) WITH (fillfactor = 70)",
        ),
    ],
    ids=["table", "view", "statement"],
)
# fmt: on
def test_an_unparseable_schema_is_reported_once(tmp_path, monkeypatch, caplog, schema, warning) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text(schema)
    for name in ("a.py", "b.py"):
        (tmp_path / name).write_text('q = "--sql\\nSELECT id FROM ok"\n')
    monkeypatch.chdir(tmp_path)

    main(["rewrite", "a.py", "b.py"])

    assert [r.getMessage() for r in caplog.records if "could not be parsed" in r.getMessage()] == [warning]


def test_check_explain_prints_the_rules_under_a_type_diagnostic(
    tmp_path, monkeypatch, capsys
) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text(
        "CREATE TABLE orders (id INTEGER NOT NULL, qty SMALLINT NOT NULL);"
    )
    (tmp_path / "q.py").write_text(
        "from sqlty import SQL\n"
        'total = SQL[tuple[int, str]]("--sql\\nSELECT SUM(qty) AS total, id FROM orders GROUP BY id")\n'
        'ids = SQL[tuple[str]]("--sql\\nSELECT id FROM orders")\n'
    )
    monkeypatch.chdir(tmp_path)

    code, out, _ = _run(["check", "--explain", "q.py"], capsys)
    out = out.splitlines()

    assert code == 1
    assert out[:4] == [
        "q.py:2: [narrow-type] SQL[tuple[int, str]] should be SQL[tuple[int, int]]",
        "  total: type and nullability by inference rule postgres.aggregate.sum-integers",
        "    Summing small integers widens to bigint so the sum fits.",
        "    Reference: PostgreSQL 17 documentation, 9.21, Table 9.60 General-Purpose Aggregate Functions "
        "(sum ( smallint ) → bigint, sum ( integer ) → bigint)",
    ]
    assert out[4].startswith("q.py:3: [narrow-type]")
    assert out[5] == "Found 2 error(s)"

    assert "inference rule" not in _run(["check", "q.py"], capsys)[1]


def test_check_reads_type_overrides(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\ndialect = "sqlite"\nschema = "schema.sql"\n\n'
        '[tool.sqlty.types]\nDATE = "datetime.date"\n"events.duration" = "datetime.timedelta"\n'
    )
    (tmp_path / "schema.sql").write_text(
        "CREATE TABLE events (day DATE NOT NULL, duration INTEGER NOT NULL);"
    )
    (tmp_path / "q.py").write_text(
        "import datetime\nfrom sqlty import SQL\n"
        'q = SQL[tuple[datetime.date, datetime.timedelta]]("--sql\\nSELECT day, duration FROM events")\n'
    )
    monkeypatch.chdir(tmp_path)

    main(["check", "q.py"])
    assert capsys.readouterr().out == ""

    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\ndialect = "sqlite"\nschema = "schema.sql"\n\n[tool.sqlty.types]\n"NOT A TYPE" = "int"\n'
    )
    with pytest.raises(SystemExit):
        main(["check", "q.py"])
    assert "[tool.sqlty.types]: `NOT A TYPE` is not a SQL type" in capsys.readouterr().err


def test_check_statistics_counts_queries(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nschema = "schema.sql"\n\n[tool.sqlty.rules]\nunknown-column = "warn"\n'
    )
    (tmp_path / "schema.sql").write_text(
        "CREATE TABLE users (id INTEGER NOT NULL, name TEXT NOT NULL);"
    )
    (tmp_path / "q.py").write_text(
        "from sqlty import SQL\n"
        'typed = SQL[tuple[int]]("--sql\\nSELECT id FROM users")\n'
        'partial = "--sql\\nSELECT id, nope FROM users"\n'
        'broken = "--sql\\nSELECT NULL::xml IS DOCUMENT"\n'
        'dynamic = f"--sql\\nSELECT {column} FROM users"\n'
        'ddl = "--sql\\nCREATE TABLE t (a INT)"\n'
        "from typing import Annotated, LiteralString\n"
        "def fetch[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...\n"
        "fetch(QUERY, int)\n"
    )
    monkeypatch.chdir(tmp_path)

    main(["check", "--statistics", "."])
    assert capsys.readouterr().out.splitlines()[-1] == (
        "Queries: 1 typed, 1 partially typed, 1 unparsed, 2 skipped (fstring-skipped: 1, dynamic-query: 1)"
    )

    main(["check", "--statistics", "-q", "."])
    assert capsys.readouterr().out == ""


def test_too_large_schema_is_reported(tmp_path, monkeypatch, caplog) -> None:
    columns = ", ".join(f"c{i} INTEGER" for i in range(4097))
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text(f"CREATE TABLE wide ({columns});")
    monkeypatch.chdir(tmp_path)

    _settings(tmp_path / "q.py")

    assert [r.getMessage() for r in caplog.records if "too large" in r.getMessage()] == [
        "Schema is too large to load; ignored: public.wide"
    ]


def test_dialect_that_does_not_check_names_is_noted(tmp_path, monkeypatch, caplog, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nschema = "schema.sql"\ndialect = "duckdb"\n'
    )
    (tmp_path / "schema.sql").write_text("CREATE TABLE orders (total NUMERIC NOT NULL);\n")
    (tmp_path / "a.py").write_text('q = "--sql\\nSELECT SUM(totl) FROM orders"\n')
    monkeypatch.chdir(tmp_path)

    main(["check", "a.py"])
    assert [r.getMessage() for r in caplog.records if "not checked" in r.getMessage()] == [
        "Table and column names are not checked for duckdb"
    ]
    caplog.clear()

    with pytest.raises(SystemExit):
        main(["check", "--dialect", "postgres", "a.py"])
    assert not [r for r in caplog.records if "not checked" in r.getMessage()]
    assert "unknown-column" in capsys.readouterr().out


def test_check_never_imports_the_checked_modules(tmp_path, monkeypatch, capsys) -> None:
    marker = tmp_path / "marker"
    (tmp_path / "ids.py").write_text(
        f"import pathlib\npathlib.Path({str(marker)!r}).write_text('imported')\n"
        "from typing import NewType\nUserId = NewType('UserId', int)\n"
    )
    (tmp_path / "app.py").write_text(
        "from typing import TypedDict\nfrom ids import UserId\nfrom sqlty import SQL\n\n"
        "class User(TypedDict):\n    id: UserId\n\n"
        'q = SQL[User]("--sql\\nSELECT id::TEXT FROM users")\n'
    )
    monkeypatch.chdir(tmp_path)
    monkeypatch.syspath_prepend(str(tmp_path))

    with pytest.raises(SystemExit):
        main(["check", "."])
    assert "User.id is UserId but query column 'id' infers str" in capsys.readouterr().out
    assert not marker.exists()

    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\ntype-modules = ["ids"]\n')
    with pytest.raises(SystemExit):
        main(["check", "."])
    assert "unknown key 'type-modules' in [tool.sqlty]: removed" in capsys.readouterr().err
    assert not marker.exists()


def test_configured_functions_apply_to_their_own_project(tmp_path, monkeypatch, capsys) -> None:
    call = 'from lib import run\n\nrun(q="--sql\\nSELECT 1::INTEGER AS n", row=tuple[str])\n'
    function = '[[tool.sqlty.functions]]\nimport-path = "lib.run"\nquery-param = "q"\n'
    for name, config in (("a", function + 'return-type-param = "row"\n'), ("b", "")):
        (tmp_path / name).mkdir()
        (tmp_path / name / "pyproject.toml").write_text(
            f'[tool.sqlty.rules]\nstale-rewrite = "ignore"\n\n[tool.sqlty]\n{config}'
        )
        (tmp_path / name / "q.py").write_text(call)
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit):
        main(["check", "a/q.py", "b/q.py"])

    out = capsys.readouterr().out
    assert "a/q.py" in out
    assert "b/q.py" not in out


HELPER_CALL = '\n\nfetch_all("SELECT nope FROM t", int)\n'


def _helper_project(root, import_path: str = "pkg.h.fetch_all") -> None:
    root.mkdir(parents=True, exist_ok=True)
    (root / "pyproject.toml").write_text(
        f'[tool.sqlty]\nschema = "schema.sql"\n\n[[tool.sqlty.functions]]\n'
        f'import-path = "{import_path}"\nquery-param = "query"\nreturn-type-param = "form"\n'
    )
    (root / "schema.sql").write_text("CREATE TABLE t (id INTEGER);\n")


@pytest.mark.parametrize(
    ("import_path", "helper", "caller", "also_checked"),
    [
        ("pkg.h.fetch_all", "pkg/h.py", "use.py", []),
        ("pkg.h.fetch_all", "src/pkg/h.py", "use.py", []),
        ("pkg.h.fetch_all", "pkg/h.py", "use.py", ["pkg/__init__.py"]),
        ("app.db.fetch_all", "backend/app/db.py", "backend/app/q.py", []),
        ("pkg.fetch_all", "pkg/h.py", "use.py", []),
    ],
)
def test_configured_functions_outside_the_checked_paths_bind_positionally(
    tmp_path, monkeypatch, capsys, import_path, helper, caller, also_checked
) -> None:
    _helper_project(tmp_path, import_path)
    (tmp_path / helper).parent.mkdir(parents=True)
    reexport = "from .h import fetch_all\n" if import_path == "pkg.fetch_all" else ""
    (tmp_path / helper).parent.joinpath("__init__.py").write_text(f"{reexport}VERSION = 1\n")
    (tmp_path / helper).write_text("def fetch_all(query, form): ...\n")
    module = import_path.rpartition(".")[0]
    (tmp_path / caller).write_text(f"from {module} import fetch_all{HELPER_CALL}")
    monkeypatch.chdir(tmp_path)

    code, out, _ = _run(["check", caller, *also_checked], capsys)

    assert code == 1
    assert f"{caller}:3: [unknown-column]" in out


def test_configured_functions_bind_only_where_their_module_is_found(
    tmp_path, monkeypatch, capsys
) -> None:
    for name in ("a", "b"):
        _helper_project(tmp_path / name)
        (tmp_path / name / "use.py").write_text(f"from pkg.h import fetch_all{HELPER_CALL}")
    (tmp_path / "a" / "pkg").mkdir()
    (tmp_path / "a" / "pkg" / "__init__.py").write_text("")
    (tmp_path / "a" / "pkg" / "h.py").write_text("def fetch_all(query, form): ...\n")
    monkeypatch.chdir(tmp_path)

    code, out, _ = _run(["check", "a/use.py", "b/use.py"], capsys)

    assert code == 1
    assert "a/use.py:3: [unknown-column]" in out
    assert "b/use.py" not in out


def test_configured_function_modules_are_never_imported(tmp_path, monkeypatch, capsys) -> None:
    marker = tmp_path / "imported.txt"
    _helper_project(tmp_path)
    (tmp_path / "pkg").mkdir()
    (tmp_path / "pkg" / "__init__.py").write_text(f"open({str(marker)!r}, 'w')\n")
    (tmp_path / "pkg" / "h.py").write_text(
        f"open({str(marker)!r}, 'w')\nraise RuntimeError\ndef fetch_all(query, form): ...\n"
    )
    (tmp_path / "use.py").write_text(f"from pkg.h import fetch_all{HELPER_CALL}")
    monkeypatch.chdir(tmp_path)
    monkeypatch.syspath_prepend(str(tmp_path))

    code, out, _ = _run(["check", "use.py"], capsys)

    assert code == 1
    assert "use.py:3: [unknown-column]" in out
    assert not marker.exists()
    assert "pkg.h" not in sys.modules


def test_complete_lists_the_names_at_a_cursor(tmp_path, monkeypatch, capsys) -> None:
    _helper_project(tmp_path)
    (tmp_path / "pkg").mkdir()
    (tmp_path / "pkg" / "h.py").write_text("def fetch_all(query, form): ...\n")
    (tmp_path / "use.py").write_text(
        'from pkg.h import fetch_all\n\nfetch_all("SELECT t. FROM t", int)\n'
    )
    monkeypatch.chdir(tmp_path)

    assert _run(["complete", "use.py:3:21"], capsys) == (0, "id\tcolumn\tt\tINT\n", "")
    code, out, _ = _run(["complete", "use.py:3:21", "--json"], capsys)
    assert json.loads(out) == {
        "start": {"line": 3, "column": 21},
        "end": {"line": 3, "column": 21},
        "incomplete": False,
        "items": [
            {"label": "id", "kind": "column", "detail": "t", "sql_type": "INT", "nullable": True}
        ],
    }
    assert _run(["complete", "use.py:1:1", "--json"], capsys) == (0, "null\n", "")
    code, _, err = _run(["complete", "missing.py:1:1"], capsys)
    assert (code, err) == (2, "sqlty: error: missing.py: no such file\n")
    code, _, err = _run(["complete", "use.py:3"], capsys)
    assert code == 2 and "expected FILE:LINE:COL" in err
    (tmp_path / "notes.txt").write_text("")
    code, _, err = _run(["complete", "notes.txt:1:1"], capsys)
    assert (code, err) == (2, "sqlty: error: notes.txt: not a Python file sqlty reads\n")


def test_complete_lists_tables_and_joins(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text(
        "CREATE TABLE t (id INTEGER);\nCREATE TABLE u (id INTEGER, t_id INTEGER REFERENCES t(id));\n"
    )
    (tmp_path / "q.py").write_text('q = "--sql\\nSELECT 1 FROM t JOIN "\n')
    monkeypatch.chdir(tmp_path)

    _, out, _ = _run(["complete", "q.py:1:34", "."], capsys)

    assert out.splitlines()[:3] == [
        "u ON u.t_id = t.id\tjoin\tpublic\t",
        "t\ttable\tpublic\t",
        "u\ttable\tpublic\t",
    ]
    assert _run(["complete", "q.py:1:1"], capsys) == (0, "", "")


def _run(argv: list[str], capsys) -> tuple[int, str, str]:
    code = 0
    try:
        main(argv)
    except SystemExit as exc:
        code = exc.code if isinstance(exc.code, int) else 1
    captured = capsys.readouterr()
    return code, captured.out, captured.err


def _out(*argv: str) -> str:
    with contextlib.redirect_stdout(io.StringIO()) as out:
        main(list(argv))
    return out.getvalue()


def _files(*argv: str) -> list[str]:
    return [Path(line).as_posix() for line in _out("check", "--show-files", *argv).splitlines()]


def _settings(path: Path, *flags: str) -> dict:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.touch()
    return tomllib.loads(_out("check", "--show-settings", *flags, str(path)))


@pytest.mark.skipif(sys.platform == "win32", reason="SIGINT is not delivered to a child on Windows")
def test_check_watch_checks_again_and_exits_130_on_ctrl_c(tmp_path) -> None:
    import signal
    import time

    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INT PRIMARY KEY);")
    (tmp_path / "q.py").write_text('q = SQL[tuple[int]]("--sql\\nSELECT id FROM users")\n')
    out = tmp_path / "out.txt"

    def wait_for(text: str) -> None:
        deadline = time.monotonic() + 20
        while text not in out.read_text() and time.monotonic() < deadline:
            time.sleep(0.05)

    with out.open("w") as stdout:
        command = [sys.executable, "-m", "sqlty", "check", "--watch", "--output-format", "json", "."]
        child = subprocess.Popen(command, cwd=tmp_path, stdout=stdout, stderr=subprocess.STDOUT)
        wait_for("[]")
        (tmp_path / "q.py").write_text('q = SQL[tuple[int]]("--sql\\nSELECT idd FROM users")\n')
        wait_for("unknown-column")
        child.send_signal(signal.SIGINT)
        code = child.wait(timeout=20)

    assert code == 130
    assert "unknown-column" in out.read_text()


def _threaded(argv: list[str], threads: str, cwd: Path) -> tuple[int, str, str]:
    env = {**os.environ, "RAYON_NUM_THREADS": threads}
    found = subprocess.run(
        [sys.executable, "-m", "sqlty", *argv], cwd=cwd, env=env, capture_output=True, text=True
    )
    return found.returncode, found.stdout, found.stderr


_UNWRAPPED = 'q = "--sql\\nSELECT 1"\n'
_WRAPPED = 'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT 1")\n'


def _project(tmp_path, config: str) -> None:
    (tmp_path / "pyproject.toml").write_text(f"[tool.sqlty]\n{config}")
    (tmp_path / "q.py").write_text("x = 1\n")


def test_missing_path_is_an_error(tmp_path, monkeypatch, capsys) -> None:
    monkeypatch.chdir(tmp_path)

    for command in ("check", "rewrite", "strip"):
        code, _, err = _run([command, "nonexist.py"], capsys)
        assert code == 2
        assert "path does not exist: nonexist.py" in err


QUERY = 'q = "--sql\\nSELECT 1::INTEGER AS n"\n'


def test_walk_skips_default_excludes(tmp_path, monkeypatch, capsys) -> None:
    for name in (".venv/lib", "node_modules/pkg", ".git/hooks", "src"):
        (tmp_path / name).mkdir(parents=True)
        (tmp_path / name / "m.py").write_text(QUERY)
    monkeypatch.chdir(tmp_path)

    code, out, _ = _run(["rewrite", "--check", "."], capsys)

    assert code == 1
    assert "Would rewrite " + str(Path("src/m.py")) in out
    assert ".venv" not in out and "node_modules" not in out and ".git" not in out


def test_explicit_files_and_excluded_roots_are_still_checked(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / ".venv").mkdir()
    (tmp_path / ".venv" / "m.py").write_text(QUERY)
    monkeypatch.chdir(tmp_path)

    assert _run(["rewrite", "--check", ".venv/m.py"], capsys)[0] == 1
    assert _run(["rewrite", "--check", ".venv"], capsys)[0] == 1


def test_exclude_and_extend_exclude(tmp_path, monkeypatch, capsys) -> None:
    for name in ("migrations", "gen/api", "keep", ".venv"):
        (tmp_path / name).mkdir(parents=True)
        (tmp_path / name / "m.py").write_text(QUERY)
    (tmp_path / "keep" / "skip_me.py").write_text(QUERY)
    monkeypatch.chdir(tmp_path)

    def checked(config: str) -> set[str]:
        (tmp_path / "pyproject.toml").write_text(f"[tool.sqlty]\n{config}")
        _, out, _ = _run(["rewrite", "--check", "."], capsys)
        return {line.split()[-1] for line in out.splitlines() if line.startswith("Would")}

    sep = os.sep
    assert checked('extend-exclude = ["migrations", "gen/*", "skip_me.py"]\n') == {f"keep{sep}m.py"}
    assert checked('exclude = ["migrations", "gen", "keep"]\n') == {f".venv{sep}m.py"}


def test_exclude_is_relative_to_the_config_file(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pkg" / "gen").mkdir(parents=True)
    (tmp_path / "gen").mkdir()
    for path in ("pkg/gen/m.py", "gen/m.py"):
        (tmp_path / path).write_text(QUERY)
    (tmp_path / "pkg" / "pyproject.toml").write_text('[tool.sqlty]\nextend-exclude = ["gen"]\n')
    monkeypatch.chdir(tmp_path)

    _, out, _ = _run(["rewrite", "--check", "."], capsys)

    assert f"gen{os.sep}m.py" in out
    assert f"pkg{os.sep}gen" not in out


def test_extended_config_reads_its_schema(tmp_path, monkeypatch) -> None:
    _tree(tmp_path, "db/schema.sql", "pkg/q.py")
    (tmp_path / "db" / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL);")
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "db/schema.sql"\n')
    (tmp_path / "pkg" / "sqlty.toml").write_text('extend = "../pyproject.toml"\n')
    (tmp_path / "pkg" / "q.py").write_text('q = "--sql\\nSELECT id FROM users"\n')
    monkeypatch.chdir(tmp_path)

    main(["rewrite", "pkg"])

    assert (tmp_path / "pkg" / "q.py").read_text() == (
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT id FROM users")\n'
    )


@pytest.mark.parametrize("changed", [["schema.sql"], ["sqlty.toml"], ["schema.sql", "a.py"]])
def test_schema_or_config_file_checks_its_project(changed, tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "sub").mkdir()
    (tmp_path / "a.py").write_text(QUERY)
    (tmp_path / "sub" / "b.py").write_text(QUERY)
    (tmp_path / "schema.sql").write_text("CREATE TABLE t (id INTEGER);\n")
    (tmp_path / "notes.sql").write_text("SELECT 1;\n")
    (tmp_path / "sqlty.toml").write_text('schema = "schema.sql"\n')
    monkeypatch.chdir(tmp_path)

    _, out, _ = _run(["rewrite", "--check", *changed], capsys)

    assert out.splitlines() == [
        "Would rewrite a.py",
        f"Would rewrite sub{os.sep}b.py",
        "2 file(s) would be rewritten",
    ]
    assert _run(["rewrite", "--check", "notes.sql"], capsys)[0] == 0


@pytest.mark.parametrize(
    ("command", "source"),
    [
        ("rewrite", QUERY),
        ("strip", 'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT 1::INTEGER")\n'),
        ("format", "q = '''--sql\nselect id,name from users'''\n"),
    ],
)
def test_exit_codes(command, source, tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "q.py").write_text(source)
    monkeypatch.chdir(tmp_path)

    assert _run([command, "--check", "q.py"], capsys)[0] == 1
    assert _run([command, "--diff", "q.py"], capsys)[0] == 1
    assert (tmp_path / "q.py").read_text() == source
    assert _run([command, "q.py"], capsys)[0] == 0
    assert _run([command, "--check", "q.py"], capsys)[0] == 0
    assert _run([command, "--diff", "q.py"], capsys)[0] == 0


def test_format_and_check_read_the_projects_sqruff_configuration(
    tmp_path, monkeypatch, capsys, caplog
) -> None:
    _project(
        tmp_path,
        'rules = { sqruff = "warn" }\n'
        '[tool.sqruff]\ndialect = "mysql"\nrules = "ST02"\n'
        "[tool.sqruff.indentation]\ntab_space_size = 2\n",
    )
    (tmp_path / "app").mkdir()
    (tmp_path / "app" / "q.py").write_text(
        "q = '''--sql\nselect a,b from t t1 where x=1'''\n"
        "r = '''--sql\nselect case when x is null then y else x end as z from t'''\n"
    )
    monkeypatch.chdir(tmp_path / "app")

    ignored = "sqruff dialect = mysql is ignored; queries are linted as postgres"
    _, out, _ = _run(["check", "q.py"], capsys)
    checked = caplog.text.count(ignored)
    _run(["format", "q.py"], capsys)

    assert [line.split(": ", 1)[1] for line in out.splitlines() if "[sqruff]" in line] == [
        "[sqruff] ST02: Unnecessary CASE statement. Use COALESCE function instead. (postgres, pyproject.toml)"
    ]
    assert (tmp_path / "app" / "q.py").read_text().startswith(
        "q = '''--sql\nselect\n  a,\n  b\nfrom t t1\nwhere x = 1'''\n"
    )
    assert (checked, caplog.text.count(ignored)) == (1, 2)
    assert _settings(Path("q.py"))["sqruff"] == {
        "files": ["pyproject.toml"],
        "rules": "ST02",
        "exclude_rules": "layout",
    }


def test_check_exit_codes(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "ok.py").write_text("x = 1\n")
    (tmp_path / "bad.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int, int]]("--sql\\nSELECT 1::INTEGER AS n")\n'
    )
    (tmp_path / "wide.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int | None]]("--sql\\nSELECT 1::INTEGER AS n")\n'
    )
    monkeypatch.chdir(tmp_path)

    assert _run(["check", "ok.py"], capsys)[0] == 0
    assert _run(["check", "bad.py"], capsys)[0] == 1
    assert _run(["check", "wide.py"], capsys)[0] == 0
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty.rules]\nnarrow-type = "warn"\n')
    assert _run(["check", "bad.py"], capsys)[0] == 0
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty.rules]\nstale-type = "error"\n')
    assert _run(["check", "wide.py"], capsys)[0] == 1


class PanicException(BaseException): ...


def _crash(monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str], exc: BaseException):
    from sqlty import _core

    def crash(argv: list[str], exits: bool = False) -> int:
        raise exc

    monkeypatch.setattr(_core, "cli", crash)
    code, _, err = _run(["version"], capsys)
    return code, err


def test_internal_error_exits_2(monkeypatch, capsys) -> None:
    code, err = _crash(monkeypatch, capsys, RuntimeError("boom"))

    assert code == 2
    assert "internal error" in err
    assert _issue_url("RuntimeError%3A%20boom", "RuntimeError%3A%20boom") in err


@pytest.mark.parametrize("files", [1, 5000])
def test_a_closed_pipe_is_not_an_internal_error(tmp_path, files) -> None:
    for n in range(files):
        (tmp_path / f"q{n}.py").touch()
    read, write = os.pipe()
    os.close(read)
    with os.fdopen(write, "w") as stdout:
        found = subprocess.run(
            [sys.executable, "-m", "sqlty", "check", "--show-files", str(tmp_path)],
            stdout=stdout,
            stderr=subprocess.PIPE,
            text=True,
        )

    assert (found.returncode, found.stderr) == (1, "")


def test_a_panic_is_an_internal_error(monkeypatch, capsys) -> None:
    code, err = _crash(monkeypatch, capsys, PanicException("boom"))

    assert code == 2
    assert _issue_url("PanicException%3A%20boom", "PanicException%3A%20boom") in err


def test_an_interrupt_is_not_an_internal_error(monkeypatch, capsys) -> None:
    with pytest.raises(KeyboardInterrupt):
        _crash(monkeypatch, capsys, KeyboardInterrupt())


def _issue_url(title: str, output: str) -> str:
    return (
        "https://github.com/jirikuncar/sqlty/issues/new?template=bug_report.yml"
        f"&title=Crash%3A%20{title}&output={output}&version="
    )


@pytest.mark.parametrize(
    ("message", "title", "output"),
    [
        ("boom\nmore", "RuntimeError%3A%20boom", "RuntimeError%3A%20boom%0Amore"),
        (
            "\u00e9" * 3000,
            "RuntimeError%3A%20" + "%C3%A9" * 66,
            "RuntimeError%3A%20" + "%C3%A9" * 1986,
        ),
    ],
)
def test_issue_url_prefills_the_bug_report_form(
    monkeypatch, capsys, message: str, title: str, output: str
) -> None:
    _, err = _crash(monkeypatch, capsys, RuntimeError(message))

    url = _issue_url(title, output)
    assert url in err
    assert "&environment=" in err.partition(url)[2]


def test_version_flag_and_command(capsys: pytest.CaptureFixture[str]) -> None:
    for argv in (["--version"], ["version"]):
        code, out, _ = _run(argv, capsys)
        assert code == 0
        assert out.startswith("sqlty ")


def test_version_json_names_the_wheel(capsys: pytest.CaptureFixture[str]) -> None:
    code, out, _ = _run(["version", "--output-format", "json"], capsys)
    assert code == 0
    found = json.loads(out)
    assert (found["version"], found["target"]["distribution"]) == (sqlty.__version__, "wheel")
    assert found["commit_info"].keys() == {"commit_hash", "commit_date"}


@pytest.mark.parametrize(
    ("shell", "values"),
    [
        ("bash", True),
        ("elvish", False),
        ("fish", True),
        ("nushell", True),
        ("powershell", False),
        ("zsh", True),
    ],
)
def test_shell_completion_covers_commands_and_rules(
    shell: str, values: bool, capsys: pytest.CaptureFixture[str]
) -> None:
    code, out, _ = _run(["generate-shell-completion", shell], capsys)
    assert code == 0
    assert "check" in out
    assert ("select-star" in out) == values


class _Terminal(io.StringIO):
    def isatty(self) -> bool:
        return True


@pytest.mark.parametrize(("no_color", "colored"), [("", True), ("1", False)])
def test_check_colors_a_terminal(
    tmp_path, monkeypatch, no_color: str, colored: bool
) -> None:
    (tmp_path / "q.py").write_text('dynamic = f"--sql\\nSELECT {column} FROM users"\n')
    monkeypatch.chdir(tmp_path)
    monkeypatch.setenv("NO_COLOR", no_color)
    monkeypatch.delenv("FORCE_COLOR", raising=False)

    with contextlib.redirect_stdout(_Terminal()) as out:
        main(["check", "q.py"])

    assert ("\x1b[1mq.py:1:\x1b[0m" in out.getvalue()) == colored


def test_no_command_prints_help(capsys: pytest.CaptureFixture[str]) -> None:
    code, out, _ = _run([], capsys)
    assert code == 0
    assert "Usage: sqlty" in out


def test_rule_command(capsys: pytest.CaptureFixture[str], caplog: pytest.LogCaptureFixture) -> None:
    code, out, _ = _run(["rule"], capsys)
    assert code == 0
    assert all(name in out for name in RULES)

    code, out, _ = _run(["rule", "select-star"], capsys)
    assert code == 0
    assert out.startswith("# select-star")

    code, _, _ = _run(["rule", "no-such-rule"], capsys)
    assert code == 2
    assert "Unknown rule 'no-such-rule'" in caplog.text


@pytest.mark.parametrize("command", ["rewrite", "strip", "check"])
def test_empty_directory_warns(
    command: str,
    tmp_path: Path,
    monkeypatch: pytest.MonkeyPatch,
    caplog: pytest.LogCaptureFixture,
    capsys: pytest.CaptureFixture[str],
) -> None:
    monkeypatch.chdir(tmp_path)
    with caplog.at_level(logging.WARNING):
        code, _, _ = _run([command, "."], capsys)
    assert code == 0
    assert "No Python files found" in caplog.text
    caplog.clear()
    with caplog.at_level(logging.WARNING):
        _run([command, ".", "--quiet"], capsys)
    assert "No Python files found" not in caplog.text


def test_verbose_names_each_changed_file(
    tmp_path: Path, monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str]
) -> None:
    monkeypatch.chdir(tmp_path)
    query = '"--sql\\nSELECT 1::INTEGER AS n"'
    (tmp_path / "q.py").write_text(f"q = {query}\n")
    _, out, _ = _run(["rewrite", "q.py", "--verbose"], capsys)
    assert "q.py" in out
    assert "SQL[" in (tmp_path / "q.py").read_text()
    _, out, _ = _run(["strip", "q.py", "--verbose"], capsys)
    assert "q.py" in out
    assert "SQL[" not in (tmp_path / "q.py").read_text()

    (tmp_path / "f.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[str]]("--sql\\nSELECT 1::INTEGER")\n'
    )
    _, out, _ = _run(["check", "f.py", "--fix", "--verbose"], capsys)
    assert "Fixed f.py" in out


def test_exclude_path_glob_outside_its_base_never_matches(tmp_path: Path, monkeypatch) -> None:
    _tree(tmp_path, "project/q.py", "other/gen.py")
    monkeypatch.chdir(tmp_path / "project")
    outside = "../other/gen.py"

    def shown(*excludes: str) -> list[str]:
        flags = [f"--exclude={glob}" for glob in excludes]
        return _files("--force-exclude", *flags, outside)

    assert shown("other/gen.py", "*/gen.py") == [outside]
    assert shown("gen.py") == []


def test_walk_skips_default_excludes_in_a_large_tree(tmp_path: Path, monkeypatch) -> None:
    _tree(tmp_path, "node_modules/x.py", *(f"pkg{d}/m{n}.py" for d in range(5) for n in range(20)))
    monkeypatch.chdir(tmp_path)

    files = _files(".")

    assert len(files) == 100
    assert not any("node_modules" in file for file in files)


def test_exclude_globs_match_names_and_relative_paths(tmp_path: Path, monkeypatch) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nexclude = ["gen_*.py", "build/**", "a/b"]\n'
    )
    for rel in ("keep.py", "gen_x.py", "sub/gen_y.py", "build/z.py", "a/b/c.py", "a/d.py"):
        path = tmp_path / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("")
    monkeypatch.chdir(tmp_path)

    assert set(_files(".")) == {"keep.py", "a/d.py"}


def _tree(root: Path, *paths: str) -> None:
    for rel in paths:
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("")


@pytest.mark.parametrize("command", ["check", "rewrite", "strip"])
@pytest.mark.parametrize(
    ("flags", "expected"),
    [
        ([], {"keep.py", "legacy/old.py", "gen/x.py"}),
        (["--extend-exclude", "legacy"], {"keep.py", "gen/x.py"}),
        (["--extend-exclude", "legacy", "--extend-exclude", "gen/*.py"], {"keep.py"}),
        (["--exclude", "legacy"], {"keep.py", "gen/x.py", "node_modules/m.py"}),
        (["--exclude", "legacy", "--exclude", "keep.py"], {"gen/x.py", "node_modules/m.py"}),
        (["--exclude", "gen", "--extend-exclude", "node_modules"], {"keep.py", "legacy/old.py"}),
    ],
)
def test_exclude_flags(tmp_path: Path, monkeypatch, capsys, command, flags, expected) -> None:
    files = ("keep.py", "legacy/old.py", "gen/x.py", "node_modules/m.py", "sub/build/b.py")
    _tree(tmp_path, *files)
    for name in files:
        (tmp_path / name).write_text(_UNWRAPPED if command != "strip" else _WRAPPED)
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nextend-exclude = ["build"]\n')
    monkeypatch.chdir(tmp_path)

    argv = [command, *flags, "."] if command == "check" else [command, "--check", *flags, "."]
    _, out, _ = _run(argv, capsys)

    found = re.findall(r"^(?:Would \w+ )?(\S+?\.py)\b", out, re.MULTILINE)
    assert {Path(path).as_posix() for path in found} == expected


def test_cli_exclude_globs_are_relative_to_the_current_directory(tmp_path, monkeypatch) -> None:
    _tree(tmp_path, "app/gen/a.py", "app/pyproject.toml", "app/b.py")
    (tmp_path / "app" / "pyproject.toml").write_text("[tool.sqlty]\n")
    monkeypatch.chdir(tmp_path)
    for glob in ("app/gen", "./app/gen", str(tmp_path.resolve() / "app" / "gen")):
        assert _files("--extend-exclude", glob, "app") == ["app/b.py"], glob


def test_isolated_ignores_every_config(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\ndialect = "mysql"\nexclude = ["gen"]\n'
        '[tool.sqlty.rules]\nselect-star-no-schema = "ignore"\n'
    )
    _tree(tmp_path, ".venv/v.py", "gen/g.py")
    (tmp_path / "q.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT * FROM t")\n'
    )
    monkeypatch.chdir(tmp_path)

    assert "[select-star-no-schema]" not in _run(["check", "."], capsys)[1]
    assert "[select-star-no-schema]" in _run(["check", "--isolated", "."], capsys)[1]
    for flags, dialect, files in (
        ([], "mysql", {".venv/v.py", "q.py"}),
        (["--isolated"], "postgres", {"gen/g.py", "q.py"}),
    ):
        assert _settings(Path("q.py"), *flags)["dialect"] == dialect
        assert set(_files(*flags, ".")) == files


def test_isolated_skips_an_invalid_config(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text("[tool.sqlty]\nbogus = 1\n")
    (tmp_path / "q.py").write_text("")
    monkeypatch.chdir(tmp_path)

    assert _run(["check", "."], capsys)[0] == 2
    assert _run(["check", "--isolated", "."], capsys)[0] == 0


@pytest.mark.parametrize(
    ("name", "content"),
    [
        ("sqlty.toml", 'schema = "db/schema.sql"\n'),
        ("pyproject.toml", '[tool.sqlty]\nschema = "db/schema.sql"\n'),
        ("Cargo.toml", '[package.metadata.sqlty]\nschema = "db/schema.sql"\n'),
        ("Cargo.toml", '[workspace.metadata.sqlty]\nschema = "db/schema.sql"\n'),
    ],
)
def test_config_file_replaces_discovery(tmp_path, monkeypatch, name, content) -> None:
    project = tmp_path / "project"
    _tree(project, "db/schema.sql", "pkg/q.py")
    (project / "db" / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL);")
    (project / "pyproject.toml").write_text('[tool.sqlty]\ndialect = "mysql"\n')
    (project / "pkg" / "q.py").write_text('q = "--sql\\nSELECT id FROM users"\n')
    config = tmp_path / "elsewhere" / name
    config.parent.mkdir()
    config.write_text(content)
    monkeypatch.chdir(project)

    main(["rewrite", "--config-file", str(config), "pkg"])

    assert (project / "pkg" / "q.py").read_text() == (
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT id FROM users")\n'
    )
    assert _settings(Path("pkg/q.py"), "--config-file", str(config))["dialect"] == "postgres"


def test_config_file_extends_a_chain(tmp_path, monkeypatch) -> None:
    (tmp_path / "base.toml").write_text('dialect = "sqlite"\n[rules]\nselect-star = "ignore"\n')
    (tmp_path / "mid.toml").write_text('extend = "base.toml"\nimport-style = "import sqlty"\n')
    (tmp_path / "sqlty.toml").write_text('extend = "mid.toml"\n')
    monkeypatch.chdir(tmp_path)

    found = _settings(tmp_path / "pkg" / "q.py", "--config-file", "sqlty.toml")

    assert (found["dialect"], found["import-style"]) == ("sqlite", "import sqlty")
    assert found["rules"] == {"select-star": "ignore"}


def test_requires_python_comes_from_the_nearest_pyproject_holding_it(tmp_path) -> None:
    (tmp_path / "pyproject.toml").write_text('[project]\nrequires-python = ">=3.15"\n')
    (tmp_path / "app").mkdir()
    (tmp_path / "app" / "pyproject.toml").write_text("[tool.sqlty]\nparam-types = true\n")
    (tmp_path / "lib").mkdir()
    (tmp_path / "lib" / "pyproject.toml").write_text('[project]\nrequires-python = ">=3.14"\n')

    assert _settings(tmp_path / "app" / "q.py")["closed-params"]
    assert not _settings(tmp_path / "lib" / "q.py")["closed-params"]


def test_requires_python_skips_a_pyproject_without_it(tmp_path, monkeypatch) -> None:
    (tmp_path / "pyproject.toml").write_text('[project]\nrequires-python = ">=3.15"\n')
    (tmp_path / "app").mkdir()
    (tmp_path / "app" / "pyproject.toml").write_text('[project]\nname = "app"\n')
    monkeypatch.chdir(tmp_path / "app")

    assert _settings(tmp_path / "app" / "q.py")["closed-params"]


@pytest.mark.parametrize(
    ("name", "content", "message"),
    [
        (None, "", "config file does not exist"),
        ("", "", "config path is not a file"),
        ("pyproject.toml", "[project]\n", "no [tool.sqlty] table"),
        (
            "Cargo.toml",
            "[package]\n",
            "no [package.metadata.sqlty] or [workspace.metadata.sqlty] table",
        ),
        ("sqlty.toml", "dialect = \n", "sqlty.toml: "),
        ("sqlty.toml", "dialet = 'mysql'\n", "did you mean 'dialect'"),
        ("sqlty.toml", "untyped = 'x'\n", "sqlty.toml: untyped must be"),
    ],
)
def test_config_file_errors(tmp_path, monkeypatch, capsys, name, content, message) -> None:
    (tmp_path / "q.py").write_text("")
    config = tmp_path / (name if name is not None else "missing.toml")
    if name:
        config.write_text(content)
    monkeypatch.chdir(tmp_path)

    code, _, err = _run(["rewrite", "--config-file", str(config), "q.py"], capsys)

    assert code == 2
    assert message in err


def test_config_and_isolated_are_exclusive(capsys) -> None:
    code, _, err = _run(["check", "--config-file", "x.toml", "--isolated"], capsys)
    assert code == 2
    assert "cannot be used with" in err


def test_inline_config_overrides(tmp_path, monkeypatch, capsys) -> None:
    _tree(tmp_path, "db/schema.sql", "gen/g.py", "q.py")
    (tmp_path / "db" / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL);")
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\ndialect = "mysql"\n[tool.sqlty.rules]\nselect-star = "error"\n'
    )
    monkeypatch.chdir(tmp_path)
    flags = [
        "-c",
        'dialect = "sqlite"',
        "--config",
        'rules.stale-type = "ignore"',
        "-c",
        'schema = "db/schema.sql"',
        "-c",
        'extend-exclude = ["gen"]',
    ]
    settings = _settings(Path("q.py"), *flags)

    assert settings["dialect"] == "sqlite"
    assert settings["rules"] == {"select-star": "error", "stale-type": "ignore"}
    assert settings["schema"]
    assert _files(*flags, ".") == ["q.py"]
    (tmp_path / "q.py").write_text('q = "--sql\\nSELECT id FROM users"\n')
    main(["rewrite", *flags, "."])
    assert 'SQL[tuple[int]]("--sql' in (tmp_path / "q.py").read_text()


def test_show_settings_prints_what_a_file_is_checked_with(tmp_path, monkeypatch) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nimport-style = "import sqlty"\ncoerce-row-types = ["app.Row"]\n'
        'queries = ["sql"]\n[tool.sqlty.types]\nDATE = "datetime.date"\n'
        '[[tool.sqlty.functions]]\nimport-path = "db.fetch"\nquery-param = "sql"\n'
    )
    monkeypatch.chdir(tmp_path)

    settings = _settings(Path("q.py"))

    assert settings["import-style"] == "import sqlty"
    assert settings["types"] == {"DATE": "datetime.date"}
    assert settings["functions"] == ["db.fetch"]
    assert (settings["coerce-row-types"], settings["queries"]) == (["app.Row"], ["sql"])
    assert settings["base"] == str(tmp_path)


def test_inline_config_works_with_isolated(tmp_path, monkeypatch) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nimport-style = "import sqlty"\n')
    monkeypatch.chdir(tmp_path)
    settings = _settings(Path("q.py"), "--isolated", "-c", 'dialect = "mysql"')

    assert (settings["dialect"], "import-style" in settings) == ("mysql", False)


def test_inline_config_exclude(tmp_path, monkeypatch) -> None:
    _tree(tmp_path, "gen/g.py", "q.py")
    monkeypatch.chdir(tmp_path)
    assert _files("-c", 'exclude = ["gen"]', ".") == ["q.py"]


@pytest.mark.parametrize(
    ("value", "message"),
    [
        ("sqlty.toml", "use --config-file for a file"),
        ("dialect = mysql", "--config 'dialect = mysql': "),
        ('dialet = "mysql"', "did you mean 'dialect'"),
        ('rules.bogus = "ignore"', "unknown rule 'bogus'"),
    ],
)
def test_inline_config_errors(tmp_path, monkeypatch, capsys, value, message) -> None:
    (tmp_path / "q.py").write_text("")
    monkeypatch.chdir(tmp_path)

    code, _, err = _run(["check", "-c", value, "q.py"], capsys)

    assert code == 2
    assert message in err


def test_rule_severity_flags(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\n[tool.sqlty.rules]\nselect-star-no-schema = "ignore"\n'
    )
    (tmp_path / "q.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT * FROM t")\n'
    )
    monkeypatch.chdir(tmp_path)

    assert _run(["check", "q.py"], capsys)[0] == 0
    assert _run(["check", "--error", "select-star-no-schema", "q.py"], capsys)[0] == 1
    code, out, _ = _run(["check", "--warn", "select-star-no-schema", "q.py"], capsys)
    assert (code, "[select-star-no-schema]" in out) == (0, True)
    flags = ["-c", 'rules.select-star-no-schema = "error"', "--error", "select-star-no-schema"]
    assert _run(["check", *flags, "--ignore", "select-star-no-schema", "q.py"], capsys)[0] == 0
    code, _, err = _run(["check", "--ignore", "select-stra", "q.py"], capsys)
    assert (code, "did you mean 'select-star'" in err) == (2, True)


def test_exit_zero(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "q.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT * FROM t")\n'
    )
    monkeypatch.chdir(tmp_path)

    assert _run(["check", "--isolated", "q.py"], capsys)[0] == 1
    code, out, _ = _run(["check", "--isolated", "--exit-zero", "q.py"], capsys)
    assert (code, "Found 1 error(s)" in out) == (0, True)


@pytest.mark.parametrize("force", [False, True])
def test_force_exclude_applies_to_named_paths(tmp_path, monkeypatch, force) -> None:
    _tree(tmp_path, "legacy/old.py", "gen_a.py", "keep.py", "sub/dist/d.py")
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nextend-exclude = ["legacy", "gen_*.py"]\n'
    )
    monkeypatch.chdir(tmp_path)
    named = ["legacy/old.py", "gen_a.py", "keep.py", "legacy", "sub/dist/d.py"]
    flags = ["--force-exclude"] if force else []

    files = set(_files(*flags, "--extend-exclude", "keep.py", *named))

    assert files == (set() if force else {"legacy/old.py", "gen_a.py", "keep.py", "sub/dist/d.py"})


def test_config_file_from_environment(tmp_path, monkeypatch) -> None:
    (tmp_path / "sqlty.toml").write_text('dialect = "sqlite"\n')
    monkeypatch.chdir(tmp_path)
    monkeypatch.setenv("SQLTY_CONFIG_FILE", "sqlty.toml")

    def dialect(*flags: str) -> str:
        return _settings(Path("q.py"), *flags)["dialect"]

    assert dialect() == "sqlite"
    assert dialect("--isolated") == "postgres"
    (tmp_path / "other.toml").write_text('dialect = "mysql"\n')
    assert dialect("--config-file", "other.toml") == "mysql"


@pytest.mark.parametrize(
    ("flags", "code"),
    [
        ([], 0),
        (["--exit-zero-on-warning"], 0),
        (["--error-on-warning"], 1),
        (["--exit-zero", "--exit-zero-on-warning"], 0),
        (["--error-on-warning", "--exit-zero"], 2),
        (["--error-on-warning", "--exit-zero-on-warning"], 2),
    ],
)
def test_warning_exit_flags(tmp_path, monkeypatch, capsys, flags, code) -> None:
    (tmp_path / "q.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT * FROM t")\n'
    )
    monkeypatch.chdir(tmp_path)

    assert _run(["check", "--warn", "select-star-no-schema", *flags, "q.py"], capsys)[0] == code


def test_force_exclude_checks_parents_without_config(tmp_path, monkeypatch) -> None:
    _tree(tmp_path, ".venv/lib/a.py", "lib/b.py")
    monkeypatch.chdir(tmp_path)
    for flags in ([], ["--isolated"]):
        named = [".venv/lib/a.py", "lib/b.py"]
        assert _files("--force-exclude", *flags, "--extend-exclude", "lib", *named) == []


@pytest.mark.parametrize(
    ("value", "message"),
    [
        ('untyped = "x"', "--config: untyped must be"),
        ('import-style = "bogus"', "--config: "),
        ("dialect=mysql", "quote strings"),
        ('functions.import-path = "a"', "functions must be an array of tables"),
    ],
)
def test_inline_config_error_names_its_source(tmp_path, monkeypatch, capsys, value, message):
    (tmp_path / "pyproject.toml").write_text("[tool.sqlty]\n")
    (tmp_path / "q.py").write_text("")
    monkeypatch.chdir(tmp_path)

    code, _, err = _run(["rewrite", "-c", value, "q.py"], capsys)

    assert code == 2
    assert message in err
    assert "pyproject.toml" not in err


_OVERRIDES = """[tool.sqlty]
schema = "schema.sql"

[tool.sqlty.rules]
narrow-type = "error"

[[tool.sqlty.overrides]]
include = ["tests/**", "conftest.py"]

[tool.sqlty.overrides.rules]
narrow-type = "ignore"

[[tool.sqlty.overrides]]
include = ["tests/legacy"]
exclude = ["test_skip.py"]

[tool.sqlty.overrides.rules]
narrow-type = "warn"
"""


def _overrides_project(tmp_path: Path) -> None:
    (tmp_path / "pyproject.toml").write_text(_OVERRIDES)
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL);")
    stale = 'from sqlty import SQL\nq = SQL[tuple[str]]("--sql\\nSELECT id FROM users")\n'
    names = ["app/q.py", "tests/test_q.py", "tests/legacy/test_old.py", "tests/legacy/test_skip.py"]
    for name in [*names, "pkg/conftest.py"]:
        (tmp_path / name).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / name).write_text(stale)


def test_overrides_set_rule_severities_per_path(tmp_path, monkeypatch, capsys) -> None:
    _overrides_project(tmp_path)
    monkeypatch.chdir(tmp_path)

    code, out, _ = _run(["check", "."], capsys)

    sep = os.sep
    assert code == 1
    assert out.splitlines()[:2] == [
        f"app{sep}q.py:2: [narrow-type] SQL[tuple[str]] should be SQL[tuple[int]]",
        f"tests{sep}legacy{sep}test_old.py:2: [narrow-type] SQL[tuple[str]] should be SQL[tuple[int]]",
    ]
    assert "Found 1 error(s), 1 warning(s)" in out


def test_a_symlink_out_of_the_project_matches_no_glob(tmp_path, monkeypatch) -> None:
    project, outside = tmp_path / "proj", tmp_path / "outside"
    project.mkdir()
    outside.mkdir()
    _overrides_project(project)
    pyproject = project / "pyproject.toml"
    pyproject.write_text(
        pyproject.read_text().replace("[tool.sqlty]\n", '[tool.sqlty]\nqueries = ["tests"]\n', 1)
    )
    (outside / "test_x.py").write_text("")
    (outside / "x.sql").write_text("SELECT 1")
    link, query = project / "tests" / "test_link.py", project / "tests" / "link.sql"
    link.symlink_to(outside / "test_x.py")
    query.symlink_to(outside / "x.sql")
    monkeypatch.chdir(project)

    assert _settings(Path("tests/test_q.py"))["rules"] == {"narrow-type": "ignore"}
    assert "narrow-type" not in _settings(Path("tests/test_link.py"))["rules"]
    assert "tests/link.sql" not in _files(".")


def test_overrides_apply_to_check_fix(tmp_path, monkeypatch, capsys) -> None:
    _overrides_project(tmp_path)
    monkeypatch.chdir(tmp_path)

    _run(["check", "--fix", "."], capsys)

    fixed = {
        p.relative_to(tmp_path).as_posix() for p in tmp_path.rglob("*.py") if "int" in p.read_text()
    }
    assert fixed == {"app/q.py", "tests/legacy/test_old.py"}


def test_rule_flags_win_over_overrides(tmp_path, monkeypatch, capsys) -> None:
    _overrides_project(tmp_path)
    monkeypatch.chdir(tmp_path)

    _, out, _ = _run(["check", "--warn", "narrow-type", "."], capsys)

    assert "Found 5 warning(s)" in out


@pytest.mark.parametrize(
    ("override", "message"),
    [
        ("include = 'tests'\n", "include must be a list of glob strings"),
        ('exclude = "tests"\n', "exclude must be a list of glob strings"),
        (
            'include = ["tests"]\nignore = ["x"]\n',
            "unknown key 'ignore' in [[tool.sqlty.overrides]]",
        ),
        (
            'include = ["tests"]\nrules = { select-starr = "ignore" }\n',
            "unknown rule 'select-starr' in [tool.sqlty.overrides.rules]",
        ),
    ],
)
def test_invalid_overrides_are_errors(tmp_path, monkeypatch, capsys, override, message) -> None:
    (tmp_path / "pyproject.toml").write_text(f"[[tool.sqlty.overrides]]\n{override}")
    monkeypatch.chdir(tmp_path)

    code, _, err = _run(["check", "."], capsys)

    assert code == 2
    assert message in err


_DATABASES = """\
[tool.sqlty]
schema = "db/app.sql"

[tool.sqlty.rules]
select-star = "error"

[tool.sqlty.databases.analytics]
dialect = "sqlite"
schema = "db/analytics.sql"
queries = ["sql"]
include = ["app/reports"]
exclude = ["legacy.py"]

[tool.sqlty.databases.analytics.rules]
narrow-type = "error"
"""


def _databases_project(tmp_path: Path) -> None:
    files = {
        "pyproject.toml": _DATABASES,
        "db/app.sql": "CREATE TABLE users (id INTEGER NOT NULL);",
        "db/analytics.sql": "CREATE TABLE events (kind TEXT NOT NULL);",
        "app/users.py": 'q = "--sql\\nSELECT * FROM users"\n',
        "app/reports/events.py": 'q = "--sql\\nSELECT * FROM events"\n',
        "app/reports/legacy.py": 'q = "--sql\\nSELECT * FROM users"\n',
        "sql/events.sql": "-- name: get_kinds\nSELECT nope FROM events;\n",
    }
    for name, text in files.items():
        (tmp_path / name).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / name).write_text(text)


def test_databases_pick_the_schema_and_rules_of_a_file(tmp_path, monkeypatch, capsys) -> None:
    _databases_project(tmp_path)
    monkeypatch.chdir(tmp_path)

    main(["rewrite", "app"])
    _, out, _ = _run(["check", "."], capsys)

    wrapped = 'from sqlty import SQL\nq = SQL[{}]("--sql\\nSELECT * FROM {}")\n'
    assert (tmp_path / "app/users.py").read_text() == wrapped.format("tuple[int]", "users")
    assert (tmp_path / "app/reports/events.py").read_text() == wrapped.format(
        "tuple[str]", "events"
    )
    assert (tmp_path / "app/reports/legacy.py").read_text() == wrapped.format("tuple[int]", "users")
    sep = os.sep
    assert out.splitlines() == [
        f"app{sep}reports{sep}events.py:2: [select-star] SELECT * used — expand to explicit column list",
        f"app{sep}reports{sep}legacy.py:2: [select-star] SELECT * used — expand to explicit column list",
        f"app{sep}users.py:2: [select-star] SELECT * used — expand to explicit column list",
        f"sql{sep}events.sql:2: [unknown-column] column `nope` does not exist in `events`",
        "Found 4 error(s)",
    ]


def test_a_database_merges_its_deprecated_columns(tmp_path, monkeypatch, capsys) -> None:
    _databases_project(tmp_path)
    pyproject = tmp_path / "pyproject.toml"
    pyproject.write_text(
        pyproject.read_text()
        + '[tool.sqlty.deprecated-columns]\n"events.kind" = { use = "type" }\n'
        + "[tool.sqlty.databases.analytics.deprecated-columns]\n"
        + '"events.kind" = { remove-after = "2027-01-01" }\n'
    )
    (tmp_path / "app/reports/events.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[str]]("--sql\\nSELECT kind FROM events")\n'
    )
    monkeypatch.chdir(tmp_path)

    _, out, _ = _run(["check", "app/reports/events.py"], capsys)

    assert out.splitlines()[0].endswith(
        "[deprecated-column] `events.kind` is deprecated, it is removed after 2027-01-01"
    )


def test_a_database_inherits_and_merges_the_project_settings(tmp_path, monkeypatch, capsys) -> None:
    _databases_project(tmp_path)
    (tmp_path / "app/reports/events.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT kind FROM events")\n'
    )
    monkeypatch.chdir(tmp_path)

    _, out, _ = _run(["check", "--dialect", "mysql", "app/reports/events.py"], capsys)

    assert out.splitlines() == [
        f"app{os.sep}reports{os.sep}events.py:2: [narrow-type] SQL[tuple[int]] should be SQL[tuple[str]]",
        "Found 1 error(s)",
    ]


def test_a_query_marker_picks_its_database(tmp_path, monkeypatch, capsys) -> None:
    _databases_project(tmp_path)
    (tmp_path / "app/mixed.py").write_text(
        'a = "--sql sqlty:db=analytics\\nSELECT kind FROM events"\n'
        'b = "--sql sqlty:db=analytic\\nSELECT id FROM users"\n'
    )
    (tmp_path / "app/reports/back.py").write_text(
        'q = "--sql sqlty:db=default\\nSELECT id FROM users"\n'
    )
    (tmp_path / "app/users.sql").write_text(
        "-- sqlty: db=default\n\n-- name: ids\nSELECT id FROM users;\n"
    )
    (tmp_path / "pyproject.toml").write_text(
        _DATABASES.replace('queries = ["sql"]', 'queries = ["sql", "app/users.sql"]')
    )
    monkeypatch.chdir(tmp_path)

    main(["rewrite", "app/mixed.py", "app/reports/back.py"])
    _, out, _ = _run(["check", "app/mixed.py", "app/users.sql"], capsys)

    assert (tmp_path / "app/mixed.py").read_text() == (
        "from sqlty import SQL\n"
        'a = SQL[tuple[str]]("--sql sqlty:db=analytics\\nSELECT kind FROM events")\n'
        'b = SQL[tuple[int]]("--sql sqlty:db=analytic\\nSELECT id FROM users")\n'
    )
    assert (tmp_path / "app/reports/back.py").read_text() == (
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql sqlty:db=default\\nSELECT id FROM users")\n'
    )
    assert out.splitlines() == [
        f"app{os.sep}mixed.py:3: [unknown-database] database `analytic` is not configured; "
        "did you mean `analytics`?",
        "Found 1 error(s)",
    ]


def test_a_database_helper_reads_its_queries_in_any_file(tmp_path, monkeypatch, capsys) -> None:
    _databases_project(tmp_path)
    (tmp_path / "pyproject.toml").write_text(
        _DATABASES
        + """
[[tool.sqlty.databases.analytics.functions]]
import-path = "app.warehouse.fetch"
query-param = "query"
return-type-param = "form"
"""
    )
    (tmp_path / "app/warehouse.py").write_text("def fetch(query, form): ...\n")
    (tmp_path / "app/users.py").write_text(
        "from app.warehouse import fetch\n"
        'fetch("SELECT kind FROM events", tuple[str])\n'
        'fetch("SELECT id FROM users", tuple[int])\n'
    )
    monkeypatch.chdir(tmp_path)

    _, out, _ = _run(["check", "app/users.py"], capsys)

    assert out.splitlines() == [
        f"app{os.sep}users.py:3: [unknown-table] table `users` is not defined in the schema",
        "Found 1 error(s)",
    ]


def test_the_server_checks_a_buffer_against_its_database(tmp_path) -> None:
    from tests.test_lsp import Server, rules

    _databases_project(tmp_path)
    server = Server(tmp_path)
    try:
        server.start(tmp_path)
        found = server.check(
            tmp_path / "app/reports/new.py", 'q = "--sql\\nSELECT nope FROM events"\n'
        )
        queries = server.check(tmp_path / "sql/new.sql", "-- name: q\nSELECT kind FROM events;\n")
    finally:
        assert server.stop() == 0
    assert rules(found) == ["unknown-column"]
    assert queries == []


@pytest.mark.parametrize(
    ("database", "message"),
    [
        ("[tool.sqlty.databases.default]\n", "a database name is letters, digits"),
        (
            "[tool.sqlty.databases.a]\nuntyped = 'skip'\n",
            "unknown key 'untyped' in [tool.sqlty.databases.a]",
        ),
        (
            "[tool.sqlty.databases.a]\ninclude = 'app'\n",
            "[tool.sqlty.databases.a] include must be a list",
        ),
        (
            "[tool.sqlty.databases.a.rules]\nselect-starr = 'x'\n",
            "in [tool.sqlty.databases.a.rules]",
        ),
    ],
)
def test_invalid_databases_are_errors(tmp_path, monkeypatch, capsys, database, message) -> None:
    (tmp_path / "pyproject.toml").write_text(database)
    monkeypatch.chdir(tmp_path)

    code, _, err = _run(["check", "."], capsys)

    assert code == 2
    assert message in err


def _gitignore_project(tmp_path: Path, config: str = "") -> set[str]:
    (tmp_path / ".git" / "info").mkdir(parents=True)
    (tmp_path / ".git" / "info" / "exclude").write_text("local.py\n")
    (tmp_path / ".gitignore").write_text("generated/\n*_pb2.py\n!keep_pb2.py\n")
    (tmp_path / "app").mkdir()
    (tmp_path / "app" / ".gitignore").write_text("build/\n")
    (tmp_path / "pyproject.toml").write_text(f"[tool.sqlty]\n{config}")
    names = [
        "generated/a.py",
        "app/b.py",
        "app/c_pb2.py",
        "app/keep_pb2.py",
        "app/build/d.py",
        "local.py",
    ]
    for name in names:
        (tmp_path / name).parent.mkdir(parents=True, exist_ok=True)
        (tmp_path / name).write_text("x = 1\n")
    return set(names)


def _walked(tmp_path: Path, *flags: str, root: str = ".") -> set[str]:
    return {(tmp_path / p).resolve().relative_to(tmp_path).as_posix() for p in _files(*flags, root)}


def test_walk_skips_what_git_ignores(tmp_path, monkeypatch) -> None:
    _gitignore_project(tmp_path)
    monkeypatch.chdir(tmp_path)

    assert _walked(tmp_path) == {"app/b.py", "app/keep_pb2.py"}
    assert _walked(tmp_path, root="app") == {"app/b.py", "app/keep_pb2.py"}


@pytest.mark.parametrize(
    ("config", "flags"),
    [
        ("respect-gitignore = false\n", []),
        ("", ["--no-respect-gitignore"]),
        ("respect-gitignore = true\n", ["--no-respect-gitignore"]),
        ("", ["-c", "respect-gitignore = false"]),
    ],
)
def test_respect_gitignore_can_be_turned_off(tmp_path, monkeypatch, config, flags) -> None:
    every = _gitignore_project(tmp_path, config)
    monkeypatch.chdir(tmp_path)

    assert _walked(tmp_path, *flags) == every


def test_gitignore_needs_a_git_work_tree(tmp_path, monkeypatch) -> None:
    every = _gitignore_project(tmp_path)
    shutil.rmtree(tmp_path / ".git")
    monkeypatch.chdir(tmp_path)

    assert _walked(tmp_path) == every


def test_ignored_files_named_on_the_command_line_are_checked(tmp_path, monkeypatch) -> None:
    _gitignore_project(tmp_path)
    monkeypatch.chdir(tmp_path)

    assert _walked(tmp_path, root="generated/a.py") == {"generated/a.py"}


_FORMATTER = """import sys
from pathlib import Path

path = Path(sys.argv[-1])
if "fail" in path.read_text():
    sys.exit("cannot format")
path.write_text("# formatted\\n" + path.read_text())
"""


def _format_project(tmp_path: Path, monkeypatch) -> None:
    (tmp_path / "fmt.py").write_text(_FORMATTER)
    command = ", ".join(f'"{part}"' for part in (Path(sys.executable).as_posix(), "fmt.py"))
    (tmp_path / "pyproject.toml").write_text(f"[tool.sqlty]\nformat-command = [{command}]\n")
    (tmp_path / "new.py").write_text('q = "--sql\\nSELECT 1::INTEGER"\n')
    (tmp_path / "done.py").write_text("x = 1\n")
    monkeypatch.chdir(tmp_path)


def test_format_command_runs_on_files_rewrite_changes(tmp_path, monkeypatch, capsys) -> None:
    _format_project(tmp_path, monkeypatch)

    _run(["rewrite", "new.py", "done.py"], capsys)

    assert (tmp_path / "new.py").read_text().startswith("# formatted\nfrom sqlty import SQL\n")
    assert (tmp_path / "done.py").read_text() == "x = 1\n"


def test_format_command_runs_before_check_reads_a_fixed_file(tmp_path, monkeypatch, capsys) -> None:
    _format_project(tmp_path, monkeypatch)
    (tmp_path / "new.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[str]]("--sql\\nSELECT 1::INTEGER")\n'
        'r = f"--sql\\nSELECT {x}"\n'
    )

    _, out, _ = _run(["check", "--fix", "new.py"], capsys)

    assert (tmp_path / "new.py").read_text().startswith("# formatted\n")
    assert "new.py:4: [fstring-skipped]" in out


def test_failing_format_command_keeps_the_file(tmp_path, monkeypatch, capsys, caplog) -> None:
    _format_project(tmp_path, monkeypatch)
    (tmp_path / "new.py").write_text('fail = "--sql\\nSELECT 1::INTEGER"\n')

    code, _, _ = _run(["rewrite", "new.py"], capsys)

    assert code == 0
    assert (tmp_path / "new.py").read_text().startswith("from sqlty import SQL\n")
    assert "format-command" in caplog.text and "cannot format" in caplog.text


def test_missing_format_command_keeps_the_file(tmp_path, monkeypatch, capsys, caplog) -> None:
    _project(tmp_path, f'format-command = ["{(tmp_path / "missing").as_posix()}"]\n')
    (tmp_path / "new.py").write_text('q = "--sql\\nSELECT 1::INTEGER"\n')
    monkeypatch.chdir(tmp_path)

    assert _run(["rewrite", "new.py"], capsys)[0] == 0
    assert (tmp_path / "new.py").read_text().startswith("from sqlty import SQL\n")
    assert "format-command" in caplog.text and "missing" in caplog.text


def test_rewrite_is_idempotent_with_ruff_format(tmp_path, monkeypatch, capsys) -> None:
    ruff = shutil.which("ruff")
    if ruff is None:
        pytest.skip("ruff is not installed")
    (tmp_path / "pyproject.toml").write_text(
        f'[tool.sqlty]\nformat-command = ["{Path(ruff).as_posix()}", "format", "--quiet"]\n'
    )
    long = ", ".join(f"{i}::INTEGER AS column_{i}" for i in range(8))
    (tmp_path / "q.py").write_text(f'q = "--sql\\nSELECT {long}"\n')
    monkeypatch.chdir(tmp_path)

    _run(["rewrite", "q.py"], capsys)
    once = (tmp_path / "q.py").read_text()
    _, out, _ = _run(["rewrite", "--check", "q.py"], capsys)

    assert once.startswith("from sqlty import SQL\n\nq = SQL[")
    assert "All files up to date" in out


def test_redundant_optional_reads_every_query_of_a_shared_row_type(
    tmp_path, monkeypatch, capsys
) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nschema = "s.sql"\n\n[tool.sqlty.rules]\nredundant-optional = "error"\n'
    )
    (tmp_path / "s.sql").write_text(
        "CREATE TABLE coupons (id INTEGER PRIMARY KEY, owner_id INTEGER);"
    )
    (tmp_path / "pkg").mkdir()
    (tmp_path / "pkg" / "__init__.py").write_text("")
    (tmp_path / "pkg" / "models.py").write_text(
        "from typing import TypedDict\nclass Coupon(TypedDict):\n    id: int\n    owner_id: int | None\n"
    )
    query = 'from sqlty import SQL\nfrom pkg.models import Coupon\nq = SQL[Coupon]("--sql\\nSELECT id, owner_id FROM coupons{}")\n'
    (tmp_path / "pkg" / "a.py").write_text(query.format(" WHERE owner_id = 1"))
    (tmp_path / "pkg" / "b.py").write_text(query.format(""))
    monkeypatch.chdir(tmp_path)

    code, out, _ = _run(["check", "."], capsys)
    assert (code, out) == (0, "")

    (tmp_path / "pkg" / "b.py").unlink()
    code, out, _ = _run(["check", "."], capsys)
    assert code == 1
    assert "pkg/a.py:3: [redundant-optional] Coupon.owner_id" in out.replace(os.sep, "/")


def test_redundant_optional_does_not_depend_on_threads(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nschema = "s.sql"\n\n[tool.sqlty.rules]\nredundant-optional = "error"\n'
    )
    (tmp_path / "s.sql").write_text(
        "CREATE TABLE a (id integer NOT NULL, x integer NOT NULL);\n"
        "CREATE TABLE b (id integer NOT NULL, x integer);\n"
    )
    (tmp_path / "app").mkdir()
    row = "class {}(TypedDict):\n    id: int\n    x: int | None\n"
    padding = "".join(row.format(f"P{n}") for n in range(2000))
    (tmp_path / "app" / "rows.py").write_text(
        "from typing import TypedDict\n" + row.format("R") + row.format("S") + padding
    )
    (tmp_path / "app" / "q1.py").write_text(
        "from sqlty import SQL\nfrom app.rows import R, S\n"
        'q1 = SQL[R]("--sql\\nSELECT id, x FROM a")\n'
        'q3 = SQL[S]("--sql\\nSELECT id, x FROM a")\n'
    )
    (tmp_path / "app" / "q2.py").write_text(
        'from sqlty import SQL\nfrom app.rows import R\nq2 = SQL[R]("--sql\\nSELECT id, x FROM b")\n'
    )
    monkeypatch.chdir(tmp_path)

    outputs = {_threaded(["check", "app"], threads, tmp_path)[1] for threads in ["1"] + ["4"] * 5}

    assert [line for out in outputs for line in out.splitlines() if "redundant" in line] == [
        f"app{os.sep}q1.py:4: [redundant-optional] S.x is int | None but query column 'x' is never NULL"
    ]


def test_rewrite_generates_typeddicts_for_json_columns(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\njson-types = "typing.TypedDict"\n')
    path = tmp_path / "q.py"
    path.write_text("q = \"--sql\\nSELECT jsonb_build_object('n', 1) AS doc\"\n")
    monkeypatch.chdir(tmp_path)
    assert _run(["rewrite", "."], capsys)[0] == 0
    assert "class Doc(typing.TypedDict):\n    n: int\n" in path.read_text()
    assert _run(["strip", "."], capsys)[0] == 0
    assert path.read_text() == "q = \"--sql\\nSELECT jsonb_build_object('n', 1) AS doc\"\n"


def test_dialect_option_takes_every_dialect(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "q.py").write_text('q = "--sql\\nSELECT 1::INTEGER AS n"\n')
    monkeypatch.chdir(tmp_path)
    code, out, _ = _run(["rewrite", "--diff", "--dialect", "DuckDB", "."], capsys)
    assert code == 1
    assert 'SQL[tuple[int]]("--sql' in out
    code, _, err = _run(["check", "--dialect", "postgress", "."], capsys)
    assert code == 2
    assert "unknown dialect 'postgress' (did you mean 'postgres'?)" in err


def test_check_project_checks_the_directory(tmp_path, monkeypatch, capsys) -> None:
    pkg = tmp_path / "pkg"
    pkg.mkdir()
    (pkg / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (pkg / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL);")
    (pkg / "q.py").write_text('q = "--sql\\nSELECT nope FROM users"\n')
    (tmp_path / "other.py").write_text('q = "--sql\\nSELECT nope FROM elsewhere"\n')
    monkeypatch.chdir(tmp_path)

    code, out, _ = _run(["check", "--project", "pkg"], capsys)
    assert (code, out.splitlines()[0]) == (
        1,
        f"{Path('pkg/q.py')}:1: [unknown-column] column `nope` does not exist in `users`",
    )


def test_check_show_settings_names_the_python_version(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\npython-version = "3.12"\n')
    (tmp_path / "q.py").write_text("")
    monkeypatch.chdir(tmp_path)

    def version(*flags: str) -> str:
        out = _run(["check", "--show-settings", *flags, "q.py"], capsys)[1]
        return next(line for line in out.splitlines() if line.startswith("python-version"))

    assert version() == 'python-version = "3.12"  # python-version'
    assert version("--python-version", "3.15") == 'python-version = "3.15"  # --python-version'


def test_check_python_reads_another_environment(tmp_path, monkeypatch, capsys) -> None:
    site = tmp_path / "env" / "lib" / "python3.12" / "site-packages"
    site.mkdir(parents=True)
    (tmp_path / "env" / "pyvenv.cfg").write_text("version_info = 3.12.4\n")
    (site / "dbhelp.py").write_text("def fetch(sql): ...\n")
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nschema = "schema.sql"\n\n'
        '[[tool.sqlty.functions]]\nimport-path = "dbhelp.fetch"\nquery-param = "sql"\n'
    )
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INT NOT NULL);")
    (tmp_path / "q.py").write_text('from dbhelp import fetch\nfetch("SELECT nope FROM users")\n')
    monkeypatch.chdir(tmp_path)

    assert _run(["check", "q.py"], capsys)[:2] == (0, "")
    code, out, _ = _run(["check", "--python", "env", "q.py"], capsys)
    assert (code, out.splitlines()[0]) == (
        1,
        "q.py:2: [unknown-column] column `nope` does not exist in `users`",
    )
    settings = _run(["check", "--show-settings", "--python", "env", "q.py"], capsys)[1]
    assert 'python-version = "3.12"  # environment' in settings
    assert _run(["check", "--python", "missing", "q.py"], capsys)[0] == 2


def test_check_add_ignore_suppresses_the_diagnostics(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INT NOT NULL);")
    (tmp_path / "q.py").write_text('q = "--sql\\nSELECT nope FROM users"\n')
    monkeypatch.chdir(tmp_path)

    assert _run(["check", "--add-ignore", "q.py"], capsys)[:2] == (
        0,
        "Added 1 ignore comment(s) in 1 file(s)\n",
    )
    assert (tmp_path / "q.py").read_text() == (
        'q = "--sql\\nSELECT nope FROM users"  # sqlty: ignore[unknown-column]\n'
    )


def test_check_baseline_hides_the_recorded_diagnostics(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INT NOT NULL);")
    (tmp_path / "q.py").write_text('q = "--sql\\nSELECT nope FROM users"\n')
    monkeypatch.chdir(tmp_path)

    assert _run(["check", "--baseline", "b.json", "--update-baseline", "q.py"], capsys)[:2] == (
        0,
        "Wrote 1 diagnostic(s) to b.json\n",
    )
    assert _run(["check", "--baseline", "b.json", "q.py"], capsys)[:2] == (0, "")


def test_check_output_formats(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nschema = "schema.sql"\n\n[tool.sqlty.rules]\nunknown-column = "error"\n'
    )
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL);")
    (tmp_path / "q.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT nmae FROM users")\n'
    )
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit):
        main(["check", "--output-format", "json", "q.py"])
    assert json.loads(capsys.readouterr().out) == [
        {
            "file": "q.py",
            "rule": "unknown-column",
            "message": "column `nmae` does not exist in `users`",
            "severity": "error",
            "line": 2,
            "start": {"line": 2, "column": 36},
            "end": {"line": 2, "column": 40},
            "fix": [],
        }
    ]

    with pytest.raises(SystemExit):
        main(["check", "--output-format", "github", "q.py"])
    assert capsys.readouterr().out == (
        "::error file=q.py,line=2,title=sqlty unknown-column::column `nmae` does not exist in `users`\n"
    )

    with pytest.raises(SystemExit):
        main(["check", "--output-format", "full", "q.py"])
    assert capsys.readouterr().out.splitlines()[:5] == [
        "q.py:2: [unknown-column] column `nmae` does not exist in `users`",
        " --> q.py:2:36",
        "  |",
        '2 | q = SQL[tuple[int]]("--sql\\nSELECT nmae FROM users")',
        "  |                                    ^^^^",
    ]


def test_check_json_locates_fixes_by_character(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "q.py").write_text(
        'from sqlty import SQL\nq = ("é", SQL[tuple[int]]("--sql\\nSELECT 1.5::REAL"))\n'
    )
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit):
        main(["check", "--output-format", "json", "q.py"])
    [diagnostic] = json.loads(capsys.readouterr().out)
    assert diagnostic["rule"] == "narrow-type"
    assert (diagnostic["start"], diagnostic["end"]) == (
        {"line": 2, "column": 15},
        {"line": 2, "column": 25},
    )
    assert diagnostic["fix"] == [
        {
            "start": {"line": 2, "column": 15},
            "end": {"line": 2, "column": 25},
            "replacement": "tuple[float]",
        }
    ]


def test_check_gitlab_output_is_a_code_quality_report(tmp_path, monkeypatch, capsys) -> None:
    import jsonschema

    (tmp_path / "q.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT 1.5::REAL")\n'
        'd = f"--sql\\nSELECT {c}"\n'
    )
    monkeypatch.chdir(tmp_path)
    monkeypatch.delenv("CI_PROJECT_DIR", raising=False)

    with pytest.raises(SystemExit):
        main(["check", "--output-format", "gitlab", "q.py"])
    report = json.loads(capsys.readouterr().out)
    schema = json.loads(
        (Path(__file__).parent / "fixtures" / "gitlab-codeclimate-schema.json").read_text()
    )
    for issue in report:
        jsonschema.validate(issue, schema)
    assert [(i["check_name"], i["severity"], i["location"]) for i in report] == [
        ("narrow-type", "major", {"path": "q.py", "lines": {"begin": 2}}),
        ("fstring-skipped", "minor", {"path": "q.py", "lines": {"begin": 3}}),
    ]


def test_check_sarif_output_is_valid_sarif(tmp_path, monkeypatch, capsys) -> None:
    import jsonschema

    (tmp_path / "q.py").write_text(
        'from sqlty import SQL\nq = ("é", SQL[tuple[int]]("--sql\\nSELECT 1.5::REAL"))\n'
    )
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit):
        main(["check", "--output-format", "sarif", "q.py"])
    log = json.loads(capsys.readouterr().out)
    schema = json.loads(
        (Path(__file__).parent / "fixtures" / "sarif-schema-2.1.0.json").read_text()
    )
    jsonschema.validate(log, schema)
    [run] = log["runs"]
    rules = {rule["id"]: rule for rule in run["tool"]["driver"]["rules"]}
    assert (
        rules["narrow-type"]["helpUri"] == "https://sqlty.kuncar.dev/reference/rules/narrow-type/"
    )
    assert rules["narrow-type"]["defaultConfiguration"] == {"level": "error"}
    region = {"startLine": 2, "startColumn": 15, "endLine": 2, "endColumn": 25}
    [result] = run["results"]
    assert result["ruleId"] == "narrow-type"
    assert result["level"] == "error"
    assert result["locations"] == [
        {"physicalLocation": {"artifactLocation": {"uri": "q.py"}, "region": region}}
    ]
    assert result["fixes"] == [
        {
            "artifactChanges": [
                {
                    "artifactLocation": {"uri": "q.py"},
                    "replacements": [
                        {"deletedRegion": region, "insertedContent": {"text": "tuple[float]"}}
                    ],
                }
            ]
        }
    ]

    with pytest.raises(SystemExit):
        main(["check", "--output-format", "sarif", str(tmp_path / "q.py")])
    [result] = json.loads(capsys.readouterr().out)["runs"][0]["results"]
    artifact = result["locations"][0]["physicalLocation"]["artifactLocation"]
    assert artifact == {"uri": (tmp_path / "q.py").as_uri()}


def test_check_reports_in_line_order(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL);")
    (tmp_path / "q.py").write_text(
        "import psycopg\n"
        "def f(conn: psycopg.Connection) -> None:\n"
        '    conn.execute("--sql\\nSELECT id FROM users WHERE id = %s", ())\n'
        '    conn.execute("--sql\\nSELECT nmae FROM users")\n'
    )
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit):
        main(["check", "q.py"])
    lines = [line.split(": [")[0] for line in capsys.readouterr().out.splitlines()[:-1]]
    assert lines == ["q.py:3", "q.py:3", "q.py:4"]


def test_json_output_stays_parseable_with_fix_and_verbose(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "q.py").write_text('q = "--sql\\nSELECT id::INTEGER FROM users"\n')
    monkeypatch.chdir(tmp_path)

    main(["check", "--fix", "-v", "--output-format", "json", "q.py"])
    out, err = capsys.readouterr()
    assert json.loads(out) == []
    assert "Fixed q.py" in err


@pytest.mark.parametrize("command", ["check", "rewrite", "strip"])
def test_a_file_that_is_not_utf8_is_skipped(tmp_path, monkeypatch, caplog, command) -> None:
    (tmp_path / "latin1.py").write_bytes('q = "caf\xe9"\n'.encode("latin-1"))
    (tmp_path / "ok.py").write_text('q = "--sql\\nSELECT 1::INTEGER"\n')
    monkeypatch.chdir(tmp_path)

    with pytest.raises(SystemExit) as exit:
        main([command, "."])
    assert exit.value.code == 2
    assert "latin1.py: not UTF-8" in caplog.text
    if command == "rewrite":
        assert (tmp_path / "ok.py").read_text().startswith("from sqlty import SQL")


@pytest.mark.parametrize("command", ["rewrite", "strip", "check --fix"])
def test_a_byte_order_mark_and_crlf_line_endings_are_kept(tmp_path, monkeypatch, command) -> None:
    source = 'q = "--sql\\nSELECT id::INTEGER FROM users"\r\nr = 1\r\n'
    if command == "strip":
        source = 'from sqlty import SQL\r\nq = SQL[tuple[int]]("--sql\\nSELECT id::INTEGER FROM users")\r\n'
    elif command == "check --fix":
        source = 'q = "--sql SELECT id::INTEGER FROM users"\r\nr = 1\r\n'
    path = tmp_path / "q.py"
    path.write_bytes(codecs.BOM_UTF8 + source.encode())
    monkeypatch.chdir(tmp_path)

    with contextlib.suppress(SystemExit):
        main([*command.split(), "q.py"])
    written = path.read_bytes()
    assert written != codecs.BOM_UTF8 + source.encode()
    assert written.startswith(codecs.BOM_UTF8)
    assert written.count(b"\r\n") == written.count(b"\n")
    assert codecs.BOM_UTF8 not in written[3:]


def test_skill_prints_lists_and_installs(tmp_path, capsys, caplog) -> None:
    skills = Path(__file__).parent.parent / "skills"
    main(["skill"])
    assert capsys.readouterr().out == (skills / "sqlty" / "SKILL.md").read_text()

    main(["skill", "--list"])
    listed = [line.split()[0] for line in capsys.readouterr().out.splitlines()]
    assert listed == sorted(path.name for path in skills.iterdir())

    for name in listed:
        main(["skill", name])
        assert capsys.readouterr().out == (skills / name / "SKILL.md").read_text()

    with pytest.raises(SystemExit) as exit:
        main(["skill", "nope"])
    assert exit.value.code == 2
    assert "Unknown skill 'nope'" in caplog.text

    main(["skill", "--install", str(tmp_path / "installed")])
    installed = {
        p.relative_to(tmp_path / "installed")
        for p in (tmp_path / "installed").rglob("*")
        if p.is_file()
    }
    assert installed == {p.relative_to(skills) for p in skills.rglob("*") if p.is_file()}
    for path in installed:
        assert (tmp_path / "installed" / path).read_text() == (skills / path).read_text()


def test_check_reads_the_named_queries_of_query_files(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "sqlty.toml").write_text('schema = "migrations/"\nqueries = ["sql/**/*.sql"]\n')
    (tmp_path / "migrations").mkdir()
    (tmp_path / "migrations" / "001.sql").write_text("CREATE TABLE users (id INT, email TEXT);\n")
    (tmp_path / "sql" / "nested").mkdir(parents=True)
    (tmp_path / "sql" / "nested" / "users.sql").write_text(
        "-- name: by-email^\nSELECT id, emial\n  FROM users WHERE email = :email;\n"
    )
    (tmp_path / "notes.sql").write_text("SELECT nope FROM nothing;\n")
    monkeypatch.chdir(tmp_path)

    expected = f"sql{os.sep}nested{os.sep}users.sql:2: [unknown-column] column `emial` does not exist in `users`; did you mean `email`?"
    for paths in (["."], ["sql"], [str(Path("sql/nested/users.sql"))]):
        code, out, _ = _run(["check", *paths], capsys)
        assert (code, out.splitlines()) == (1, [expected, "Found 1 error(s)"])
    code, out, _ = _run(["check", "--output-format", "json", "."], capsys)
    [found] = json.loads(out)
    assert (found["start"], found["end"]) == ({"line": 2, "column": 12}, {"line": 2, "column": 17})
    assert _run(["check", "notes.sql", "migrations"], capsys)[:2] == (0, "")


def test_check_reports_tenant_policies_on_the_schema_files(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "sqlty.toml").write_text('schema = "db/"\n')
    (tmp_path / "db").mkdir()
    (tmp_path / "db" / "001.sql").write_text("CREATE TABLE notes (id INT, org_id INT);\n")
    (tmp_path / "db" / "002.sql").write_text(
        "ALTER TABLE notes ENABLE ROW LEVEL SECURITY;\n"
        "CREATE POLICY t ON notes USING (org_id = current_setting('app.org')::int);\n"
    )
    (tmp_path / "app").mkdir()
    (tmp_path / "app" / "q.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int | None]]("--sql\\nSELECT id FROM notes WHERE org_id = %s")\n'
    )
    monkeypatch.chdir(tmp_path)

    expected = f"db{os.sep}002.sql:1: [tenant-policy] `notes` has row-level security without `FORCE ROW LEVEL SECURITY`, so its owner sees every tenant"
    for paths in (["."], ["db"], [str(Path("db/002.sql"))]):
        code, out, _ = _run(["check", *paths], capsys)
        assert (code, out.splitlines()) == (0, [expected, "Found 1 warning(s)"])
    assert _run(["check", "app"], capsys)[:2] == (0, "")
    (tmp_path / "db" / "002.sql").write_text(
        "-- sqlty: ignore[tenant-policy]\n" + (tmp_path / "db" / "002.sql").read_text()
    )
    assert _run(["check", "."], capsys)[:2] == (0, "")


def test_check_verbose_prints_the_types_of_named_queries(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "sqlty.toml").write_text('schema = "schema.sql"\nqueries = "sql/"\n')
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INT NOT NULL, email TEXT);\n")
    (tmp_path / "sql").mkdir()
    (tmp_path / "sql" / "users.sql").write_text(
        "-- name: by-email^\nSELECT id, email FROM users WHERE email = :email;\n"
        "-- name: drop!\nDELETE FROM users WHERE id = $1;\n"
        "-- name: broken\nSELECT nope FROM users;\n"
    )
    monkeypatch.chdir(tmp_path)

    code, out, _ = _run(["check", "-v", "."], capsys)

    path = f"sql{os.sep}users.sql"
    assert (code, out.splitlines()) == (
        1,
        [
            f"{path}:6: [unknown-column] column `nope` does not exist in `users`",
            f"{path}: by_email(email: str) -> tuple[int, str]",
            f"{path}: drop($1: int) -> None",
            f"{path}: broken() -> unknown",
            "Found 1 error(s)",
        ],
    )
    assert _run(["check", "-v", "--output-format", "json", "."], capsys)[1].startswith("[")


def test_check_verbose_names_sqlc_and_aiosql_placeholders(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "sqlty.toml").write_text('schema = "schema.sql"\nqueries = "sql/"\n')
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INT NOT NULL, email TEXT);\n")
    (tmp_path / "sql").mkdir()
    (tmp_path / "sql" / "sqlc.sql").write_text(
        "-- name: GetUser :one\nSELECT id FROM users WHERE email = sqlc.arg(email) AND id = @id;\n"
    )
    (tmp_path / "sql" / "aiosql.sql").write_text(
        "-- name: by-user^\nSELECT email FROM users WHERE id = :user.id;\n"
    )
    monkeypatch.chdir(tmp_path)

    code, out, _ = _run(["check", "-v", "."], capsys)

    assert code == 0
    assert f"sql{os.sep}sqlc.sql: GetUser(email: str, id: int) -> tuple[int]" in out.splitlines()
    assert f"sql{os.sep}aiosql.sql: by_user(user.id: int) -> tuple[str | None]" in out.splitlines()


def test_check_skips_a_query_file_that_is_not_utf8(tmp_path, monkeypatch, capsys, caplog) -> None:
    (tmp_path / "sqlty.toml").write_text('schema = "schema.sql"\nqueries = "sql/"\n')
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INT NOT NULL);\n")
    (tmp_path / "sql").mkdir()
    (tmp_path / "sql" / "users.sql").write_bytes(
        b"-- name: by-id\nSELECT nope FROM users; -- \xff\n"
    )
    monkeypatch.chdir(tmp_path)

    code, out, _ = _run(["check", "."], capsys)

    assert (code, out) == (2, "")
    assert "users.sql: not UTF-8" in caplog.text


def test_check_reads_no_query_file_outside_its_config(tmp_path, monkeypatch, capsys) -> None:
    project = tmp_path / "project"
    project.mkdir()
    (project / "sqlty.toml").write_text('schema = "schema.sql"\nqueries = ["*.sql"]\n')
    (project / "schema.sql").write_text("CREATE TABLE users (id INT NOT NULL);\n")
    (tmp_path / "users.sql").write_text("-- name: by-id\nSELECT nope FROM users;\n")
    monkeypatch.chdir(project)

    assert _run(["check", "--config-file", "sqlty.toml", "../users.sql"], capsys) == (0, "", "")


def test_rust_cli_raises_what_its_streams_raise(monkeypatch) -> None:
    from sqlty._core import cli

    class Closed:
        def write(self, text: str) -> int:
            raise OSError("closed")

        def flush(self) -> None:
            pass

    monkeypatch.setattr(sys, "stdout", Closed())

    with pytest.raises(OSError, match="closed"):
        cli(["sqlty", "rule"])


def test_a_check_that_exits_next_reports_the_same(tmp_path, capsys) -> None:
    from sqlty._core import cli

    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INT NOT NULL);\n")
    (tmp_path / "q.py").write_text('q = "--sql\\nSELECT nope FROM users"\n')
    argv = ["sqlty", "check", "--schema", str(tmp_path / "schema.sql"), str(tmp_path)]

    found = [(cli(argv, exits=exits), capsys.readouterr()) for exits in (False, True)]

    assert found[0] == found[1]
    assert found[0][0] == 1


@pytest.mark.parametrize(
    ("files", "argv", "message"),
    [
        ({}, ["--config-file", "missing.toml"], "config file does not exist"),
        ({}, ["--config-file", "."], "config path is not a file"),
        ({"sqlty.toml": "dialect = \n"}, ["--config-file", "sqlty.toml"], "sqlty.toml: "),
        ({}, ["-c", "dialect"], "expects a TOML assignment"),
        ({}, ["-c", "dialect=mysql"], "quote strings"),
        ({}, ["--error", "select-starr"], "unknown rule 'select-starr'"),
        ({"pyproject.toml": '[tool.sqlty]\njson-types = "x"\n'}, [], "json-types must be"),
        (
            {
                "pyproject.toml": '[tool.sqlty]\nschema = "s.sql"\n[tool.sqlty.types]\n"NOT A TYPE" = "int"\n',
                "s.sql": "",
            },
            [],
            "[tool.sqlty.types]: `NOT A TYPE` is not a SQL type",
        ),
        ({"sub/pyproject.toml": "[tool.sqlty]\ndialet = 'mysql'\n"}, [], "did you mean 'dialect'"),
    ],
)
def test_show_files_reports_config_errors(tmp_path, monkeypatch, capsys, files, argv, message):
    _tree(tmp_path, "q.py", *files)
    for name, text in files.items():
        (tmp_path / name).write_text(text)
    monkeypatch.chdir(tmp_path)

    code, _, err = _run(["check", "--show-files", *argv, "."], capsys)

    assert code == 2
    assert message in err


def test_breaking_reports_a_missing_path(tmp_path, monkeypatch, capsys) -> None:
    (tmp_path / "old.sql").write_text("")
    monkeypatch.chdir(tmp_path)

    code, _, err = _run(["breaking", "--against", "old.sql", "nonexist.py"], capsys)

    assert (code, "path does not exist: nonexist.py" in err) == (2, True)


def test_show_files_checks_the_project_of_its_config(tmp_path, monkeypatch) -> None:
    _tree(tmp_path, "app/q.py", "app/pyproject.toml")
    (tmp_path / "app" / "pyproject.toml").write_text("[tool.sqlty]\n")
    monkeypatch.chdir(tmp_path)

    assert _files("app/pyproject.toml") == ["app/q.py"]


def test_breaking_warns_about_its_schemas(tmp_path, monkeypatch, caplog) -> None:
    _tree(tmp_path, "duck/q.py", "pg/q.py")
    (tmp_path / "duck" / "pyproject.toml").write_text(
        '[tool.sqlty]\nschema = "schema.sql"\ndialect = "duckdb"\n'
    )
    (tmp_path / "duck" / "schema.sql").write_text("CREATE TABLE (;\n")
    (tmp_path / "pg" / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (tmp_path / "pg" / "schema.sql").write_text(
        "CREATE TABLE t (a INT);\n"
        "ALTER TABLE ONLY t ADD CONSTRAINT pk PRIMARY KEY (a) WITH (fillfactor = 70);\n"
    )
    monkeypatch.chdir(tmp_path)

    (tmp_path / "old.sql").write_text("")
    main(["breaking", "--against", "old.sql", "duck", "pg"])
    assert [r.getMessage() for r in caplog.records] == [
        "Table and column names are not checked for duckdb",
        "Schema table  could not be parsed; its columns are unknown",
        "Schema statement could not be parsed and is ignored: "
        "ALTER TABLE ONLY t ADD CONSTRAINT pk PRIMARY KEY (a) WITH (fillfactor = 70)",
    ]


def test_the_server_routes_the_helpers_of_a_database(tmp_path) -> None:
    from tests.test_lsp import Server, rules

    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty.databases.analytics]\nschema = "events.sql"\n'
        "[[tool.sqlty.databases.analytics.functions]]\n"
        'import-path = "warehouse.fetch"\nquery-param = "query"\nreturn-type-param = "form"\n'
    )
    (tmp_path / "events.sql").write_text("CREATE TABLE events (n INTEGER NOT NULL);")
    (tmp_path / "warehouse.py").write_text(
        "def fetch[T](query: str, form: type[T]) -> list[T]: ...\n"
    )
    text = 'from warehouse import fetch\nfetch("SELECT n FROM events", tuple[str])\n'
    server = Server(tmp_path)
    try:
        server.start(tmp_path)
        found = server.check(tmp_path / "q.py", text)
    finally:
        assert server.stop() == 0
    assert rules(found) == ["column-type-mismatch"]
