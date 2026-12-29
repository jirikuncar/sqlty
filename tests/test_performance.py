import time

import pytest

from sqlty import _core, core

pytestmark = pytest.mark.timing

STRINGS = 20_000
BOUND_SECONDS = 0.5


def _source() -> str:
    return "".join(f"x{i} = 'abc'\n" for i in range(STRINGS))


def _best_of(fn, source: str, runs: int = 3) -> float:
    best = float("inf")
    for _ in range(runs):
        start = time.perf_counter()
        fn(source)
        best = min(best, time.perf_counter() - start)
    return best


def test_check_source_scales_linearly() -> None:
    assert _best_of(_core.check_source, _source()) < BOUND_SECONDS


def test_rewrite_source_scales_linearly() -> None:
    assert _best_of(_core.rewrite_source, _source()) < BOUND_SECONDS


def _queries(count: int) -> str:
    return "".join(
        f'q{i} = SQL[tuple[int]]("--sql\\nSELECT {i}::INTEGER")\nr{i} = "--sql\\nSELECT {i}::INTEGER AS x"\n'
        for i in range(count)
    )


def test_wrapped_and_unwrapped_queries_scale_linearly() -> None:
    small, large = _queries(500), _queries(4000)
    for fn in (_core.check_source, _core.rewrite_source, _core.query_sites):
        assert _best_of(fn, large) < 24 * _best_of(fn, small) + 0.005, fn.__name__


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
    assert _best_of(_core.check_source, large) < 24 * _best_of(_core.check_source, small) + 0.005


DEPTH = 20
NESTED = {
    "mysql a + b": ("mysql", " + ".join(["id"] * DEPTH)),
    "minus": ("postgres", "-(" * DEPTH + "id" + ")" * DEPTH),
    "abs": ("postgres", "abs(" * DEPTH + "id" + ")" * DEPTH),
    "or": ("postgres", " OR ".join(["id = 1"] * DEPTH)),
    "sqlite ceil": ("sqlite", "ceil(" * DEPTH + "id" + ")" * DEPTH),
}


@pytest.mark.parametrize(("dialect", "expr"), NESTED.values(), ids=NESTED.keys())
def test_nested_expressions_scale_linearly(dialect: str, expr: str) -> None:
    sql = f"SELECT {expr} AS x FROM users"
    start = time.perf_counter()
    core.analyze_select(
        sql, dialect=dialect, schema_sql="CREATE TABLE users (id INTEGER NOT NULL);"
    )
    assert time.perf_counter() - start < BOUND_SECONDS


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
        start = time.perf_counter()
        assert _core.cli(["sqlty", "check", "-q", "."]) == 0
        best = min(best, time.perf_counter() - start)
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
        start = time.perf_counter()
        assert _core.cli(["sqlty", "check", "-q", str(project)]) == 0
        best = min(best, time.perf_counter() - start)
    return best


@pytest.mark.parametrize("preview", [False, True])
@pytest.mark.parametrize("query", ["q{i}", "sql"])
def test_query_variables_in_one_function_scale_linearly(
    tmp_path, preview: bool, query: str
) -> None:
    small = _check_function_seconds(tmp_path, 100, preview, query)
    large = _check_function_seconds(tmp_path, 1600, preview, query)
    assert large < 16 * small + 0.05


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
        start = time.perf_counter()
        assert _core.cli(["sqlty", "check", "-q", str(project)]) == 1
        best = min(best, time.perf_counter() - start)
    return best


@pytest.mark.parametrize("alias", ["Literal[{}]", "tuple[{}]", "'tuple[{}]'"])
def test_aliases_in_the_return_type_of_a_helper_scale_linearly(tmp_path, alias: str) -> None:
    small = _check_alias_seconds(tmp_path, 2000, alias)
    large = _check_alias_seconds(tmp_path, 8000, alias)
    assert large < 6 * small + 0.05
