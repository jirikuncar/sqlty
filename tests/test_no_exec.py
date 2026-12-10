"""``check`` resolves row types from source: it never executes, evaluates or imports what a source names.

`tests._no_exec` fails any test in which it does; ``tests/no_exec_allowlist.txt`` lists the
functions that still do and may only shrink. See AGENTS.md#no-exec.
"""

from __future__ import annotations

import sys
import textwrap

import pytest

from sqlty.core import check_source
from tests import _no_exec
from tests._core_views import main


def test_no_new_call_executes_code() -> None:
    assert sorted(_no_exec.sites().keys() - _no_exec.allowed()) == []


def test_allowlist_names_only_calls_that_exist() -> None:
    """Removing the last such call of a function removes its line too."""
    assert sorted(_no_exec.allowed() - _no_exec.sites().keys()) == []


def _sqlty_function(body: str):
    """``body`` compiled as function ``f`` of ``sqlty/core.py``, on lines that import nothing."""
    path = _no_exec.SRC / "core.py"
    imports = _no_exec._import_lines(str(path))
    assert imports is not None
    line = next(n for n in range(2, 10_000) if not {n, n + 1} & imports)
    source = "\n" * (line - 2) + "def f():\n" + textwrap.indent(body, "    ")
    namespace: dict[str, object] = {}
    exec(compile(source, str(path), "exec"), namespace)  # noqa: S102
    return namespace["f"]


@pytest.mark.parametrize(
    ("body", "what"),
    [
        ("exec('x = 1')", "exec of <string>"),
        ("eval('1 + 1')", "exec of <string>"),
        ("__import__('no_exec_marker')", "import no_exec_marker"),
        # importlib.import_module raises the import audit event from Python 3.15.
        *[
            ("import importlib\nimportlib.import_module('no_exec_marker')", "import no_exec_marker")
            for _ in range(sys.version_info >= (3, 15))
        ],
    ],
)
def test_guard_catches(body: str, what: str, tmp_path, monkeypatch) -> None:
    (tmp_path / "no_exec_marker.py").write_text("")
    monkeypatch.syspath_prepend(str(tmp_path))
    monkeypatch.delitem(sys.modules, "no_exec_marker", raising=False)
    _sqlty_function(body)()
    found, _no_exec._violations[:] = list(_no_exec._violations), []
    assert any(v.startswith("sqlty.core:f ran " + what) for v in found), found


def test_checking_never_executes_the_code_it_reads(tmp_path, monkeypatch, capsys) -> None:
    markers = {name: tmp_path / f"{name}.marker" for name in ("ids", "pkg", "helper", "api")}

    def writes(name: str) -> str:
        return f"import pathlib\npathlib.Path({str(markers[name])!r}).write_text('ran')\n"

    (tmp_path / "pyproject.toml").write_text(
        '[tool.sqlty]\nschema = "schema.sql"\n\n[[tool.sqlty.functions]]\n'
        'import-path = "pkg.h.fetch_all"\nquery-param = "query"\nreturn-type-param = "form"\n'
    )
    (tmp_path / "schema.sql").write_text("CREATE TABLE users (id INTEGER NOT NULL);\n")
    (tmp_path / "pkg").mkdir()
    (tmp_path / "pkg" / "__init__.py").write_text(writes("pkg"))
    (tmp_path / "pkg" / "h.py").write_text(
        writes("helper") + "raise RuntimeError\ndef fetch_all(query, form): ...\n"
    )
    (tmp_path / "ids.py").write_text(
        writes("ids") + "from typing import NewType\nUserId = NewType('UserId', int)\n"
    )
    (tmp_path / "app.py").write_text(
        "from typing import TypedDict\nfrom ids import UserId\nfrom sqlty import SQL\n\n"
        "class User(TypedDict):\n    id: UserId\n\n"
        'q = SQL[User]("--sql\\nSELECT id::TEXT FROM users")\n'
        "from pkg.h import fetch_all\n"
        'fetch_all("SELECT nope FROM users", int)\n'
    )
    (tmp_path / "api_ids.py").write_text(
        writes("api") + "from typing import NewType\nUserId = NewType('UserId', int)\n"
    )
    monkeypatch.chdir(tmp_path)
    monkeypatch.syspath_prepend(str(tmp_path))
    for module in ("ids", "pkg", "pkg.h", "api_ids"):
        monkeypatch.delitem(sys.modules, module, raising=False)

    with pytest.raises(SystemExit):
        main(["check", "."])
    out = capsys.readouterr().out
    unresolved = (
        "from typing import TypedDict\nfrom api_ids import UserId\nfrom sqlty import SQL\n\n"
        'class User(TypedDict):\n    id: UserId\n\nq = SQL[User]("--sql\\nSELECT id::TEXT FROM users")\n'
    )

    assert "User.id is UserId but query column 'id' infers str" in out
    assert "app.py:10: [unknown-column] column `nope` does not exist in `users`" in out
    assert check_source(unresolved) == []
    assert [name for name, marker in markers.items() if marker.exists()] == []
    assert not {"ids", "pkg", "pkg.h", "api_ids"} & sys.modules.keys()
