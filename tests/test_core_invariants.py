from __future__ import annotations

import ast
import builtins
import collections
import dataclasses
import io
import re
import time
import tokenize
import tomllib
from pathlib import Path
from typing import Any

import pytest

import sqlty.core as core
from sqlty._core import query_sites
from sqlty.core import Diagnostic, ParsedSource, helper_sites
from tests._core_views import NAME_RULES
from tests._mdtest.parser import parse
from tests._mdtest.runner import comments, string_constants, without_generated

ROOT = Path(__file__).resolve().parent.parent
MARKDOWN = [
    *sorted((ROOT / "tests" / "mdtest").rglob("*.md")),
    *sorted((ROOT / "docs").rglob("*.md")),
]


def _readable(text: str, kind: str) -> bool:
    try:
        return kind != "python" or bool(ast.parse(text))
    except SyntaxError:
        return False


def _corpus(kind: str) -> list[Any]:
    params = []
    for md in [*MARKDOWN, ROOT / "python" / "README.md"]:
        for section in parse(md):
            settings = section.settings
            options = core.Settings(
                dialect=settings.get("dialect", "postgres"),
                schema_sql=section.schema_sql,
                import_style=settings.get("import-style"),
                untyped=settings.get("untyped") == "sentinel",
                json_types=settings.get("json-types", "typing.Any"),
                row_style=settings.get("row-style", "tuple"),
                param_types=settings.get("param-types", True),
            )
            units = [u for u in section.units if u.lang == kind and _readable(u.code.text, kind)]
            for i, unit in enumerate(units):
                name = f"{md.relative_to(ROOT)}::{section.name}" + (f"::{i}" if i else "")
                params.append(pytest.param(unit.code.text, options, id=name))
    return params


PYTHON = _corpus("python")
SQL = _corpus("sql")


def test_every_inference_rule_is_asserted() -> None:
    rules = {
        rule["id"]
        for path in (ROOT / "rust" / "crates" / "sqlty-sql" / "rules").rglob("*.inference.toml")
        for table in tomllib.loads(path.read_text()).values()
        for rule in table
    }
    asserted = {
        rule
        for md in [*MARKDOWN, ROOT / "python" / "README.md"]
        for line in re.findall(r"^-- rules: .*", md.read_text(), re.MULTILINE)
        for rule in line.split()
    }
    assert sorted(rules - asserted) == []


DRIVERS = ROOT / "rust" / "crates" / "sqlty-drivers" / "drivers"


def _value_asserted(texts: list[str], configured: str, reads: dict[str, str]) -> bool:
    return any(
        re.search(
            rf"^-- columns: [^:]+: {re.escape(host)}( \| None)? \({sql}[()]", text, re.MULTILINE
        )
        for text in texts
        if configured in text
        for sql, host in reads.items()
    )


def _send_asserted(texts: list[str], package: str, sends: dict[str, Any]) -> bool:
    sent = (ROOT / "tests/mdtest/check/sent_param_types.md").read_text()
    types = [host.rpartition(".")[2] for host in sends.get("types", {})]
    if not all(re.search(rf": {host}\b", sent) for host in types):
        return False
    return "strict" not in sends or any(
        re.search(rf"expects {re.escape(host)}(\[[^\]]*\])?, got str", text)
        for text in texts
        if f"import {package}" in text
        for host in sends["strict"]
    )


def test_every_driver_entry_is_asserted() -> None:
    texts = [md.read_text() for md in [*MARKDOWN, ROOT / "python" / "README.md"]]
    engine_tests = "".join(
        path.read_text() for path in (ROOT / "rust/crates/sqlty-wasm/tests").glob("*.rs")
    )
    matched = {
        entry
        for text in texts
        for entry in re.findall(r"^# drivers: \d+ (\S+)$", text, re.MULTILINE)
    }
    unasserted = []
    for path in sorted(DRIVERS.rglob("*.driver.toml")):
        definition = tomllib.loads(path.read_text())
        name = path.name.removesuffix(".driver.toml")
        package = definition["driver"]["package"]
        unasserted += [
            values["id"]
            for values in definition.get("values", [])
            if not (
                f'"{values["id"]}"' in engine_tests
                if definition["driver"]["language"] in {"go", "typescript"}
                else _value_asserted(
                    texts,
                    f'dialect = "{definition["driver"]["dialects"][0]}"'
                    if values.get("baseline")
                    else f'driver = "{name}"',
                    values["reads"],
                )
            )
        ]
        templates = [definition["templates"]] if "templates" in definition else []
        unasserted += [
            entry["id"]
            for entry in [*templates, *definition.get("codecs", [])]
            if f'"{entry["id"]}"' not in engine_tests
        ]
        unasserted += [
            sends["id"]
            for sends in definition.get("sends", [])
            if not _send_asserted(texts, package, sends)
        ]
        if definition["driver"]["language"] != "go":
            unasserted += [
                call["id"] for call in definition.get("calls", []) if call["id"] not in matched
            ]
    assert unasserted == []


@pytest.mark.parametrize(("source", "options"), PYTHON)
def test_rewrite_and_strip_are_idempotent(source: str, options: core.Settings) -> None:
    for command in (core.rewrite_source, core.strip_source):
        once = command(source, options)
        assert command(once, options) == once


@pytest.mark.parametrize("eol", ["\n", "\r\n"], ids=["lf", "crlf"])
@pytest.mark.parametrize(("source", "options"), PYTHON)
def test_strip_undoes_rewrite(source: str, options: core.Settings, eol: str) -> None:
    style = options.import_style
    own_lines = {style or "from sqlty import SQL", "from sqlty import UNTYPED"}
    if (
        own_lines & {line.strip() for line in source.splitlines()}
        or core.strip_source(source, options) != source
    ):
        pytest.skip("source already uses sqlty")
    source = source.replace("\n", eol)
    rewritten = core.rewrite_source(source, options)
    assert core.strip_source(rewritten, options) == source


@pytest.mark.parametrize(("source", "options"), PYTHON)
def test_fix_leaves_nothing_stale(source: str, options: core.Settings) -> None:
    fixed = core.fix_source(source, options)
    stale = [
        d
        for d in core.check_source(fixed, options)
        if d["rule"] in ("stale-rewrite", "stale-type", "narrow-type", "optional-row")
    ]
    assert not stale


@pytest.mark.parametrize(("source", "options"), PYTHON)
def test_written_params_fit(source: str, options: core.Settings) -> None:
    rewritten = core.rewrite_source(source, dataclasses.replace(options, param_types=True))

    def mismatches(text: str) -> list[str]:
        return sorted(
            d["message"]
            for d in core.check_source(text, options)
            if d["rule"] == "params-type-mismatch"
        )

    assert mismatches(rewritten) == mismatches(source), rewritten


@pytest.mark.parametrize(("source", "options"), PYTHON)
def test_diagnostics_underline_their_subject(source: str, options: core.Settings) -> None:
    def underlined(text: str) -> list[tuple[str, str, list[str]]]:
        parsed, data = ParsedSource(text), text.encode()
        found = []
        for d in core.check_source(text, options):
            assert 0 <= d["start"] < d["end"] <= len(data), d
            assert parsed.position(d["start"])[0] >= d["line"], d
            edits = [data[start:end].decode() for start, end, _ in d["fix"]]
            subject = data[d["start"] : d["end"]].decode().replace("\r\n", "\n")
            found.append((d["rule"], subject, [edit.replace("\r\n", "\n") for edit in edits]))
        return found

    assert underlined(source.replace("\n", "\r\n")) == underlined(source)


@pytest.mark.parametrize(("source", "options"), PYTHON)
def test_each_fix_stands_alone(source: str, options: core.Settings) -> None:
    options = dataclasses.replace(options, json_types="typing.Any", row_style="tuple")
    expected = collections.Counter(core.fix_source(source, options).splitlines())
    data = source.encode()
    for diagnostic in core.check_source(source, options):
        if not diagnostic["fix"]:
            continue
        fixed, end = b"", 0
        for start, stop, replacement in sorted(diagnostic["fix"]):
            assert start >= end, diagnostic
            fixed += data[end:start] + replacement.encode()
            end = stop
        quick = (fixed + data[end:]).decode()
        assert _unbound(quick) <= _unbound(source), (diagnostic, quick)
        alone = core.fix_source(quick, options)
        extra = collections.Counter(alone.splitlines())
        extra.subtract(expected)
        assert all(n >= 0 for n in extra.values()), (diagnostic, alone)
        assert all(line.startswith(("import ", "from ")) for line, n in extra.items() if n), alone


def _unbound(source: str) -> set[str]:
    tree = ast.parse(source)
    bound = set(dir(builtins))
    for node in ast.walk(tree):
        match node:
            case ast.ImportFrom(names=[ast.alias(name="*")]):
                return set()
            case ast.Import(names=names) | ast.ImportFrom(names=names):
                bound |= {(alias.asname or alias.name).split(".")[0] for alias in names}
            case ast.Name(ctx=ast.Store()):
                bound.add(node.id)
            case ast.FunctionDef() | ast.AsyncFunctionDef() | ast.ClassDef() | ast.TypeAlias():
                bound.add(ast.unparse(node.name) if isinstance(node, ast.TypeAlias) else node.name)
            case ast.arg() | ast.TypeVar() | ast.ParamSpec() | ast.TypeVarTuple():
                bound.add(node.arg if isinstance(node, ast.arg) else node.name)
    loaded = {
        node.id
        for node in ast.walk(tree)
        if isinstance(node, ast.Name) and isinstance(node.ctx, ast.Load)
    }
    return loaded - bound


def _check_outputs(source: str, options: core.Settings) -> None:
    original = without_generated(source)
    expected, kept = string_constants(original), comments(original)
    rewritten = without_generated(core.rewrite_source(source, options))
    assert (string_constants(rewritten), comments(rewritten)) == (expected, kept), rewritten
    stripped = core.strip_source(source, options)
    assert (string_constants(stripped), comments(stripped)) == (expected, kept), stripped
    fixed = core.fix_source(source, options)
    ast.parse(fixed)
    assert comments(without_generated(fixed)) == kept, fixed
    assert core.fix_source(fixed, options) == fixed


def _tail(query: str) -> str:
    return _MARKER_LINE.split(query, maxsplit=1)[-1]


_MARKER_LINE = re.compile(r"^.*--\s*sql\b.*\n", re.IGNORECASE | re.MULTILINE)


@pytest.mark.parametrize(("source", "options"), PYTHON)
def test_completion_finds_what_check_reads(source: str, options: core.Settings) -> None:
    parsed = ParsedSource(source)
    style = options.import_style
    tokens = list(tokenize.generate_tokens(io.StringIO(source).readline))
    templates = {
        token.start[0] for token in tokens if token.type == getattr(tokenize, "TSTRING_START", None)
    }
    expected = collections.Counter(
        _tail(text)
        for line, kind, text in query_sites(
            source, import_style=style, any_calls=parsed.any_calls(style)
        )
        if kind == "query" and line not in templates
    )
    expected.update(
        _tail(query)
        for _, queries, _, start in helper_sites(parsed, None)
        if start is not None
        for query in queries
    )
    found: list[str] = []
    joined = False
    for token in tokens:
        if token.type in (tokenize.NL, tokenize.COMMENT):
            continue
        if token.type != tokenize.STRING:
            joined = False
            continue
        (row, col), quote = token.end, 3 if token.string.endswith(('"""', "'''")) else 1
        if (
            core.complete_source(source, row, col - quote + 1, core.Settings(import_style=style))
            is None
        ):
            joined = False
            continue
        value = ast.literal_eval(token.string)
        if joined:
            found[-1] += value
        else:
            found.append(value)
        joined = True
    assert collections.Counter(map(_tail, found)) == expected


@pytest.mark.parametrize(("source", "options"), PYTHON)
def test_outputs_parse(source: str, options: core.Settings) -> None:
    _check_outputs(source, options)


@pytest.mark.parametrize(("source", "options"), PYTHON)
def test_crlf_outputs(source: str, options: core.Settings) -> None:
    source = source if source.endswith("\n") else source + "\n"
    crlf = source.replace("\n", "\r\n")
    _check_outputs(crlf, options)
    to_crlf = lambda text: text.replace("\n", "\r\n")  # noqa: E731
    assert core.rewrite_source(crlf, options) == to_crlf(core.rewrite_source(source, options))
    assert core.strip_source(crlf, options) == to_crlf(core.strip_source(source, options))
    assert core.fix_source(crlf, options) == to_crlf(core.fix_source(source, options))


def test_fragments() -> None:
    source = (
        "b = ('--sql\\nSELECT 1::INTEGER '  # c\n     'AS n')\n"
        'n = f"""{x:\n}"""\n'
        'x = f"{"("}"\n'
    )
    _check_outputs(source, core.Settings(untyped=True))


def test_sum_of_an_unknown_schema_column_is_untyped() -> None:
    schema = "CREATE TABLE users (id INT);"
    assert core.analyze_select("SELECT SUM(nope) FROM users", schema_sql=schema) == [
        core.ColumnInfo(name="sum", python_type=None, sql_type=None)
    ]
    assert [
        (d["rule"], d["message"])
        for d in _name_diagnostics("SELECT SUM(nope) FROM users", schema_sql=schema)
    ] == [("unknown-column", "column `nope` does not exist in `users`")]


def _name_diagnostics(sql: str, **options: Any) -> list[Diagnostic]:
    return [
        d
        for d in core.check_source(_marked(sql), core.Settings(**options))
        if d["rule"] in NAME_RULES
    ]


def _marked(sql: str) -> str:
    return f"q = {'--sql\n' + sql!r}\n"


QUERY_SCHEMA = (
    "CREATE TABLE users (id BIGINT PRIMARY KEY, email TEXT NOT NULL);"
    "CREATE TABLE orders (id BIGINT PRIMARY KEY, user_id BIGINT NOT NULL REFERENCES users (id),"
    " status TEXT NOT NULL)"
)


@pytest.mark.parametrize(
    ("sql", "expected"),
    [
        ("SELECT u.nope FROM users u", [("unknown-column", "error", "u.nope")]),
        ("SELECT naïve FROM users", [("unknown-column", "error", "naïve")]),
        ("SELECT x.id FROM users u", [("unknown-table", "error", "x.id")]),
        ("SELECT id FROM missing", [("unknown-table", "error", "missing")]),
        (
            "SELECT id FROM users u JOIN orders o ON o.user_id = u.id",
            [("ambiguous-column", "error", "id")],
        ),
        (
            "INSERT INTO orders (id, user_id) VALUES (1, 2)",
            [("insert-missing-column", "error", None)],
        ),
        ("SELECT my_udf(id) FROM users", [("unknown-function", "warn", "my_udf")]),
        ("SELECT u.email FROM users u JOIN orders o ON o.id = u.id", []),
    ],
)
def test_name_diagnostics_fields(sql: str, expected: list[tuple[object, ...]]) -> None:
    source = _marked(sql).encode()
    whole = source[source.index(b"'") : source.rindex(b"'") + 1]
    found = _name_diagnostics(sql, schema_sql=QUERY_SCHEMA)
    assert [(d["rule"], d["severity"], source[d["start"] : d["end"]].decode()) for d in found] == [
        (rule, severity, text or whole.decode()) for rule, severity, text in expected
    ]


def test_name_diagnostics_rules() -> None:
    sql = "SELECT u.email FROM users u JOIN orders o ON o.id = u.id"
    assert [
        (d["rule"], d["severity"])
        for d in _name_diagnostics(sql, schema_sql=QUERY_SCHEMA, rules={"entity-mismatch": "warn"})
    ] == [("entity-mismatch", "warn")]
    sql = "SELECT nope FROM users"
    assert _name_diagnostics(sql, schema_sql=QUERY_SCHEMA, rules={"unknown-column": "ignore"}) == []


def test_crlf_continuation() -> None:
    source = 'q = "--sql\\nSELECT 1::INTEGER " \\\r\n    "AS n"\r\n'
    for output in (core.rewrite_source(source), core.fix_source(source)):
        assert 'SQL[tuple[int]]("--sql\\nSELECT 1::INTEGER " \\\r\n    "AS n")' in output
        ast.parse(output)


@pytest.fixture()
def many_queries() -> str:
    return "\n".join(
        f'q{i} = "--sql\\nSELECT id::INTEGER FROM t{i}"\nx{i} = {i}' for i in range(50)
    )


@pytest.mark.timing
@pytest.mark.parametrize(
    ("name", "budget_ms"),
    [("rewrite_source", 500), ("strip_source", 200), ("check_source", 500)],
)
def test_latency(many_queries: str, name: str, budget_ms: int) -> None:
    source = core.rewrite_source(many_queries) if name == "strip_source" else many_queries
    start = time.perf_counter()
    getattr(core, name)(source)
    elapsed_ms = (time.perf_counter() - start) * 1000
    assert elapsed_ms < budget_ms, f"{name}: {elapsed_ms:.0f} ms for 50 queries"


@pytest.mark.timing
def test_infer_type_latency() -> None:
    start = time.perf_counter()
    for _ in range(100):
        core.infer_type("SELECT id::INTEGER, name::TEXT FROM users")
    assert (time.perf_counter() - start) * 10 < 50, "infer_type: over 50 ms per call"


@pytest.mark.parametrize(
    "source", ['q = "--sql\\nSELECT 1"', "x = 1\n"], ids=["marker", "no-marker"]
)
@pytest.mark.parametrize("name", ["rewrite_source", "strip_source", "fix_source", "check_source"])
def test_unsupported_import_style_raises(name: str, source: str) -> None:
    with pytest.raises(ValueError, match="Unsupported import-style: 'from x import SQL'"):
        getattr(core, name)(source, core.Settings(import_style="from x import SQL"))


@pytest.mark.parametrize("aggregate", ["SUM", "AVG"])
def test_user_type_check_of_an_aggregate_of_an_unknown_column(aggregate: str) -> None:
    source = (
        "from typing import NamedTuple\nfrom sqlty import SQL\n"
        "class Row(NamedTuple):\n    total: float\n"
        f'q = SQL[Row]("--sql\\nSELECT {aggregate}(nope) AS total FROM users")\n'
    )
    assert [
        d["rule"]
        for d in core.check_source(source, core.Settings(schema_sql="CREATE TABLE users (id INT);"))
    ] == ["unknown-column", "nullable-mismatch"]


@pytest.mark.parametrize("newline", ["\n", "\r\n"])
def test_fix_suppression_follows_inserted_import(newline: str) -> None:
    source = (
        '"""Doc."""\nr = "--sql\\nSELECT id FROM t"\n'
        'q = "--sql\\nSELECT * FROM t"  # sqlty: ignore[select-star]\n'
    ).replace("\n", newline)
    fixed = core.fix_source(source, core.Settings(schema_sql="CREATE TABLE t (id INT);"))
    assert fixed.count("from sqlty import SQL") == 1
    assert f'SELECT * FROM t")  # sqlty: ignore[select-star]{newline}' in fixed


@pytest.mark.parametrize(
    "source",
    [
        'q = "--" "sql\\nSELECT 1"\n',
        'q = ("-"\n    "-sql\\nSELECT 1")\n',
        'q = ("--s"  # why\n    "ql\\nSELECT 1")\n',
    ],
)
def test_split_marker_is_not_skipped(source: str) -> None:
    assert [d["rule"] for d in core.check_source(source)] == ["stale-rewrite"]
