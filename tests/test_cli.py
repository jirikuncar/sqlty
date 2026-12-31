from __future__ import annotations

import codecs
import contextlib
import io
import json
import os
import shutil
import subprocess
import sys
import tomllib
from pathlib import Path

import pytest

import sqlty
from tests._core_views import RULES, main

HELPER_CALL = '\n\nfetch_all("SELECT nope FROM t", int)\n'


def _helper_project(root, import_path: str = "pkg.h.fetch_all") -> None:
    root.mkdir(parents=True, exist_ok=True)
    (root / "pyproject.toml").write_text(
        f'[tool.sqlty]\nschema = "schema.sql"\n\n[[tool.sqlty.functions]]\n'
        f'import-path = "{import_path}"\nquery-param = "query"\nreturn-type-param = "form"\n'
    )
    (root / "schema.sql").write_text("CREATE TABLE t (id INTEGER);\n")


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


def _settings(path: Path, *flags: str) -> dict:
    path.parent.mkdir(parents=True, exist_ok=True)
    path.touch()
    return tomllib.loads(_out("check", "--show-settings", *flags, str(path)))


def _threaded(argv: list[str], threads: str, cwd: Path) -> tuple[int, str, str]:
    env = {**os.environ, "RAYON_NUM_THREADS": threads}
    found = subprocess.run(
        [sys.executable, "-m", "sqlty", *argv], cwd=cwd, env=env, capture_output=True, text=True
    )
    return found.returncode, found.stdout, found.stderr


def _project(tmp_path, config: str) -> None:
    (tmp_path / "pyproject.toml").write_text(f"[tool.sqlty]\n{config}")
    (tmp_path / "q.py").write_text("x = 1\n")


class PanicException(BaseException): ...


def _crash(monkeypatch: pytest.MonkeyPatch, capsys: pytest.CaptureFixture[str], exc: BaseException):
    from sqlty import _core

    def crash(argv: list[str], exits: bool = False) -> int:
        raise exc

    monkeypatch.setattr(_core, "cli", crash)
    code, _, err = _run(["version"], capsys)
    return code, err


def _issue_url(title: str, output: str) -> str:
    return (
        "https://github.com/jirikuncar/sqlty/issues/new?template=bug_report.yml"
        f"&title=Crash%3A%20{title}&output={output}&version="
    )


class _Terminal(io.StringIO):
    def isatty(self) -> bool:
        return True


def _tree(root: Path, *paths: str) -> None:
    for rel in paths:
        path = root / rel
        path.parent.mkdir(parents=True, exist_ok=True)
        path.write_text("")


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


@pytest.mark.parametrize(
    ("output_format", "schema"),
    [("gitlab", "gitlab-codeclimate-schema.json"), ("sarif", "sarif-schema-2.1.0.json")],
)
def test_reports_follow_the_schema_of_their_format(
    tmp_path, monkeypatch, capsys, output_format, schema
) -> None:
    import jsonschema

    (tmp_path / "q.py").write_text(
        'from sqlty import SQL\nq = SQL[tuple[int]]("--sql\\nSELECT 1.5::REAL")\n'
        'd = f"--sql\\nSELECT {c}"\n'
    )
    monkeypatch.chdir(tmp_path)
    monkeypatch.delenv("CI_PROJECT_DIR", raising=False)

    code, out, _ = _run(["check", "--output-format", output_format, "q.py"], capsys)

    assert (code, "narrow-type" in out, "fstring-skipped" in out) == (1, True, True)
    found = json.loads(out)
    expected = json.loads((Path(__file__).parent / "fixtures" / schema).read_text())
    for instance in found if output_format == "gitlab" else [found]:
        jsonschema.validate(instance, expected)


@pytest.mark.parametrize(("no_color", "colored"), [("", True), ("1", False)])
def test_check_colors_a_terminal(tmp_path, monkeypatch, no_color: str, colored: bool) -> None:
    (tmp_path / "q.py").write_text('dynamic = f"--sql\\nSELECT {column} FROM users"\n')
    monkeypatch.chdir(tmp_path)
    monkeypatch.setenv("NO_COLOR", no_color)
    monkeypatch.delenv("FORCE_COLOR", raising=False)

    with contextlib.redirect_stdout(_Terminal()) as out:
        main(["check", "q.py"])

    assert ("\x1b[1mq.py:1:\x1b[0m" in out.getvalue()) == colored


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


def test_format_and_check_read_the_projects_sqruff_configuration(
    tmp_path, monkeypatch, capsys, caplog
) -> None:
    _project(
        tmp_path,
        'rules = { sqruff = "warn" }\n'
        '[tool.sqruff.core]\ndialect = "mysql"\nrules = "ST02"\n'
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
    assert (
        (tmp_path / "app" / "q.py")
        .read_text()
        .startswith("q = '''--sql\nselect\n  a,\n  b\nfrom t t1\nwhere x = 1'''\n")
    )
    assert (checked, caplog.text.count(ignored)) == (1, 2)
    assert _settings(Path("q.py"))["sqruff"] == {
        "files": ["pyproject.toml"],
        "rules": "ST02",
        "exclude_rules": "layout",
    }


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


def test_a_symlink_out_of_the_project_matches_no_glob(tmp_path, monkeypatch) -> None:
    project, outside = tmp_path / "proj", tmp_path / "outside"
    _tree(tmp_path, "proj/tests/test_q.py", "outside/test_x.py", "outside/x.sql")
    (project / "pyproject.toml").write_text(
        '[tool.sqlty]\nqueries = ["tests"]\n[[tool.sqlty.overrides]]\ninclude = ["tests/**"]\n'
        'rules = { narrow-type = "ignore" }\n'
    )
    (project / "tests" / "test_link.py").symlink_to(outside / "test_x.py")
    (project / "tests" / "link.sql").symlink_to(outside / "x.sql")
    monkeypatch.chdir(project)

    assert _settings(Path("tests/test_q.py"))["rules"] == {"narrow-type": "ignore"}
    assert "narrow-type" not in _settings(Path("tests/test_link.py")).get("rules", {})
    assert "link.sql" not in _out("check", "--show-files", ".")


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


def test_version_json_names_the_wheel(capsys: pytest.CaptureFixture[str]) -> None:
    code, out, _ = _run(["version", "--output-format", "json"], capsys)
    assert code == 0
    found = json.loads(out)
    assert (found["version"], found["target"]["distribution"]) == (sqlty.__version__, "wheel")
    assert found["commit_info"].keys() == {"commit_hash", "commit_date"}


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


@pytest.mark.parametrize(
    "command",
    [
        ["check"],
        ["check", "--statistics"],
        ["check", "--fix"],
        ["rewrite"],
        ["rewrite", "--check"],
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
    (code, out, err), written = outputs[0]
    assert out or err or written != sorted(files.values())
    if command == ["rewrite", "--check"]:
        assert code == 1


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
        command = [
            sys.executable,
            "-m",
            "sqlty",
            "check",
            "--watch",
            "--output-format",
            "json",
            ".",
        ]
        child = subprocess.Popen(command, cwd=tmp_path, stdout=stdout, stderr=subprocess.STDOUT)
        wait_for("[]")
        (tmp_path / "q.py").write_text('q = SQL[tuple[int]]("--sql\\nSELECT idd FROM users")\n')
        wait_for("unknown-column")
        child.send_signal(signal.SIGINT)
        code = child.wait(timeout=20)

    assert code == 130
    assert "unknown-column" in out.read_text()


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
