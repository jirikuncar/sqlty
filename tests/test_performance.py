import time
from collections.abc import Callable

import pytest

from sqlty import _core, core
from tests._timing import best_of

pytestmark = pytest.mark.timing


def _strings(count: int) -> str:
    return "".join(f"x{i} = 'abc'\n" for i in range(count))


def test_check_source_scales_linearly() -> None:
    small, large = _strings(2500), _strings(20_000)
    assert best_of(_core.check_source, large) < 24 * best_of(_core.check_source, small) + 0.005


def test_rewrite_source_scales_linearly() -> None:
    small, large = _strings(2500), _strings(20_000)
    assert best_of(_core.rewrite_source, large) < 24 * best_of(_core.rewrite_source, small) + 0.005


def _queries(count: int) -> str:
    return "".join(
        f'q{i} = SQL[tuple[int]]("--sql\\nSELECT {i}::INTEGER")\nr{i} = "--sql\\nSELECT {i}::INTEGER AS x"\n'
        for i in range(count)
    )


def test_wrapped_and_unwrapped_queries_scale_linearly() -> None:
    small, large = _queries(500), _queries(4000)
    for fn in (_core.check_source, _core.rewrite_source, _core.query_sites):
        assert best_of(fn, large) < 24 * best_of(fn, small) + 0.005, fn.__name__


def test_strip_source_scales_linearly() -> None:
    small, large = (core.rewrite_source(_queries(count)) for count in (500, 4000))
    assert best_of(core.strip_source, large) < 24 * best_of(core.strip_source, small) + 0.005


def test_infer_type_scales_linearly() -> None:
    small, large = (
        f"SELECT {', '.join(f'c{i}::INTEGER' for i in range(count))} FROM users"
        for count in (128, 1024)
    )
    assert best_of(core.infer_type, large) < 24 * best_of(core.infer_type, small) + 0.005


def _fixes_with_imports(count: int) -> str:
    query = "SELECT CASE WHEN true THEN 1 ELSE {} END, now()"
    return "from datetime import date\nfrom sqlty import SQL\n" + "".join(
        f'q{i} = SQL("--sql\\n{query.format(i)}")\nr{i} = SQL[tuple[str]]("--sql\\n{query.format(i)}")\n'
        for i in range(count)
    )


def test_fixes_that_add_imports_scale_linearly() -> None:
    small, large = _fixes_with_imports(250), _fixes_with_imports(2000)
    fixes = {diag["rule"]: diag["fix"] for diag in core.check_source(small)}
    for rule in ("stale-rewrite", "narrow-type"):
        assert any("import typing\n" in text for *_, text in fixes[rule]), rule
    assert best_of(_core.check_source, large) < 24 * best_of(_core.check_source, small) + 0.005


NESTED: dict[str, tuple[str, Callable[[int], str]]] = {
    "mysql a + b": ("mysql", lambda depth: " + ".join(["id"] * depth)),
    "minus": ("postgres", lambda depth: "-(" * depth + "id" + ")" * depth),
    "abs": ("postgres", lambda depth: "abs(" * depth + "id" + ")" * depth),
    "or": ("postgres", lambda depth: " OR ".join(["id = 1"] * depth)),
    "sqlite ceil": ("sqlite", lambda depth: "ceil(" * depth + "id" + ")" * depth),
}


@pytest.mark.parametrize(("dialect", "expr"), NESTED.values(), ids=NESTED.keys())
def test_nested_expressions_scale_linearly(dialect: str, expr: Callable[[int], str]) -> None:
    def analyze(sql: str) -> None:
        core.analyze_select(
            sql, dialect=dialect, schema_sql="CREATE TABLE users (id INTEGER NOT NULL);"
        )

    small, large = (f"SELECT {expr(depth)} AS x FROM users" for depth in (10, 20))
    assert best_of(analyze, large) < 4 * best_of(analyze, small) + 0.005


def _check_seconds(root, monkeypatch, count: int, key: str, files: dict[str, str]) -> float:
    project = root / f"{key}{count}"
    project.mkdir()
    (project / "pyproject.toml").write_text(
        f'[tool.sqlty]\ndialect = "postgres"\n{key} = "{files["dir"]}/"\n'
    )
    (project / "app").mkdir()
    (project / "app" / "q.py").write_text('q = """--sql\nSELECT 1 AS x"""\n')
    (project / files["dir"]).mkdir()
    for i in range(count):
        (project / files["dir"] / f"{i:05}.sql").write_text(files["text"].format(i=i))
    monkeypatch.chdir(project)
    best = float("inf")
    for _ in range(2):
        start = time.process_time()
        assert _core.cli(["sqlty", "check", "-q", "."]) == 0
        best = min(best, time.process_time() - start)
    return best


@pytest.mark.parametrize(
    ("key", "files"),
    [
        ("schema", {"dir": "migrations", "text": "CREATE TABLE t{i} (id integer);\n"}),
        ("queries", {"dir": "sql", "text": "-- name: q{i}\nSELECT 1 AS x;\n"}),
    ],
)
def test_many_schema_or_query_files_scale_linearly(tmp_path, monkeypatch, key, files) -> None:
    small = _check_seconds(tmp_path, monkeypatch, 1000, key, files)
    large = _check_seconds(tmp_path, monkeypatch, 8000, key, files)
    assert large < 12 * small + 0.05


def _check_function_seconds(root, count: int, preview: bool, query: str) -> float:
    project = root / f"{query}{count}"
    (project / "app").mkdir(parents=True)
    (project / "pyproject.toml").write_text(
        f'[tool.sqlty]\ndialect = "postgres"\nschema = "schema.sql"\npreview = {str(preview).lower()}\n'
    )
    (project / "schema.sql").write_text("CREATE TABLE users (id integer PRIMARY KEY);\n")
    (project / "app" / "__init__.py").write_text("")
    (project / "app" / "db.py").write_text(
        "from typing import Annotated, LiteralString\n\nfrom sqlty import SQL\n\n\n"
        "def fetch_all[T](query: Annotated[LiteralString, SQL], form: type[T], /) -> list[T]: ...\n"
    )
    (project / "app" / "m.py").write_text(
        "from app.db import fetch_all\n\n\ndef find() -> None:\n"
        + "".join(
            f'    {query.format(i=i)} = "SELECT id FROM users WHERE id = {i}"\n'
            f"    r{i} = fetch_all({query.format(i=i)}, tuple[int])\n"
            for i in range(count)
        )
    )
    best = float("inf")
    for _ in range(2):
        start = time.process_time()
        assert _core.cli(["sqlty", "check", "-q", str(project)]) == 0
        best = min(best, time.process_time() - start)
    return best


@pytest.mark.parametrize("preview", [False, True])
@pytest.mark.parametrize("query", ["q{i}", "sql"])
def test_query_variables_in_one_function_scale_linearly(
    tmp_path, preview: bool, query: str
) -> None:
    small = _check_function_seconds(tmp_path, 100, preview, query)
    large = _check_function_seconds(tmp_path, 1600, preview, query)
    assert large < 24 * small + 0.05


def _check_alias_seconds(root, count: int, alias: str) -> float:
    project = root / f"{alias}{count}"
    project.mkdir()
    (project / "pyproject.toml").write_text('[tool.sqlty]\nschema = "schema.sql"\n')
    (project / "schema.sql").write_text("CREATE TABLE users (nickname text);\n")
    (project / "m.py").write_text(
        "from typing import Annotated, Literal, LiteralString, TypeAlias, TypeVar\n\nfrom sqlty import SQL\n\n"
        'U = TypeVar("U")\n'
        f"Big: TypeAlias = {alias.format(', '.join('1' * count))}\n"
        "def fetch[T](query: Annotated[LiteralString, SQL], form: type[T]) -> "
        f"tuple[{'Big[T], ' * count}T]: ...\n"
        + 'fetch("SELECT nickname FROM users", str)\n'
        * (count // 8)
    )
    best = float("inf")
    for _ in range(2):
        start = time.process_time()
        assert _core.cli(["sqlty", "check", "-q", str(project)]) == 1
        best = min(best, time.process_time() - start)
    return best


@pytest.mark.parametrize("alias", ["Literal[{}]", "tuple[{}]", "'tuple[{}]'"])
def test_aliases_in_the_return_type_of_a_helper_scale_linearly(tmp_path, alias: str) -> None:
    small = _check_alias_seconds(tmp_path, 2000, alias)
    large = _check_alias_seconds(tmp_path, 8000, alias)
    assert large < 6 * small + 0.05
