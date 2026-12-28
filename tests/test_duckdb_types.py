from __future__ import annotations

import importlib.util
import re
import sys
from pathlib import Path
from types import ModuleType

import pytest

from sqlty import core
from tests._value_types import matches

duckdb = pytest.importorskip("duckdb")

ROOT = Path(__file__).resolve().parent.parent

SCHEMA = """
CREATE TABLE t (
    i INTEGER NOT NULL, b BIGINT NOT NULL, h HUGEINT NOT NULL, u UBIGINT NOT NULL,
    s SMALLINT NOT NULL, d DECIMAL(10, 2) NOT NULL, f FLOAT NOT NULL, g DOUBLE NOT NULL,
    v VARCHAR NOT NULL, bl BLOB NOT NULL, bo BOOLEAN NOT NULL, dt DATE NOT NULL,
    tm TIME NOT NULL, ts TIMESTAMP NOT NULL, tz TIMESTAMPTZ NOT NULL, iv INTERVAL NOT NULL,
    uu UUID NOT NULL, j JSON NOT NULL, l INTEGER[] NOT NULL, a INTEGER[3] NOT NULL,
    st STRUCT(a INT, b VARCHAR) NOT NULL, m MAP(VARCHAR, INT) NOT NULL,
    un UNION(n INT, s VARCHAR) NOT NULL, n INTEGER
);
"""
ROW = """
INSERT INTO t VALUES (
    1, 2, 3, 4, 5, 6.5, 1.5, 2.5, 'x', '\\x00'::BLOB, TRUE, DATE '2024-01-02',
    TIME '10:00', TIMESTAMP '2024-01-02 10:00', TIMESTAMPTZ '2024-01-02 10:00:00+00',
    INTERVAL 1 DAY, uuid(), '{"a": 1}', [1, 2], [1, 2, 3], {'a': 1, 'b': 'x'},
    MAP {'k': 1}, union_value(n := 1), NULL
)
"""

PYTHON = {
    "INTEGER": "int",
    "BIGINT": "int",
    "HUGEINT": "int",
    "UBIGINT": "int",
    "SMALLINT": "int",
    "TINYINT": "int",
    "DECIMAL": "decimal.Decimal",
    "FLOAT": "float",
    "DOUBLE": "float",
    "VARCHAR": "str",
    "BLOB": "bytes",
    "BOOLEAN": "bool",
    "DATE": "datetime.date",
    "TIME": "datetime.time",
    "TIMESTAMP": "datetime.datetime",
    "TIMESTAMP WITH TIME ZONE": "datetime.datetime",
    "INTERVAL": "datetime.timedelta",
    "UUID": "uuid.UUID",
}

QUERIES = [
    "SELECT i, b, h, u, s, d, f, g FROM t",
    "SELECT v, bl, bo, dt, tm, ts, tz, iv, uu FROM t",
    "SELECT l, a, st, m, un FROM t",
    "SELECT i + b AS sum_, i * 2 AS twice, d + 1 AS dplus, g / 2 AS half, -i AS neg FROM t",
    "SELECT count(*) AS n, sum(i) AS total, max(v) AS top, min(dt) AS first FROM t",
    "SELECT lower(v) AS lo, length(v) AS len, v || 'y' AS cat, upper(v) AS up FROM t",
    "SELECT dt + INTERVAL 1 DAY AS later, ts - INTERVAL 1 HOUR AS earlier FROM t",
    "SELECT CASE WHEN bo THEN i ELSE 0 END AS c, coalesce(n, i) AS co, nullif(i, 0) AS ni FROM t",
    "SELECT CAST(i AS VARCHAR) AS vs, CAST(v AS VARCHAR) AS vv, i::BIGINT AS ib FROM t",
    "SELECT l[1] AS first_item, st.a AS field FROM t",
    "SELECT extract(year FROM ts) AS y, extract(epoch FROM ts) AS e, extract(day FROM dt) AS d FROM t",
]

NESTED_SCHEMA = """
CREATE TABLE z (
    id INTEGER NOT NULL, l INTEGER[] NOT NULL, ln INTEGER[], v VARCHAR[] NOT NULL,
    ll INTEGER[][] NOT NULL, a INTEGER[3] NOT NULL, s SMALLINT NOT NULL, x DOUBLE NOT NULL,
    m MAP(VARCHAR, INTEGER) NOT NULL, mn MAP(VARCHAR, INTEGER), name VARCHAR NOT NULL,
    note VARCHAR, st STRUCT(a INTEGER, b STRUCT(c VARCHAR), "a b" INTEGER) NOT NULL,
    stn STRUCT(a INTEGER), aa INTEGER[2][] NOT NULL, n INTEGER
);
"""
NESTED_ROWS = """
INSERT INTO z VALUES
    (1, [3, 1], [2], ['b', 'a'], [[1], [2, 3]], [1, 2, 3], 4, 1.5, MAP {'k': 1},
     MAP {'k': 1}, 'n', 'o', {'a': 1, 'b': {'c': 'x'}, 'a b': 2}, {'a': 1}, [[1, 2]], 1),
    (2, [], NULL, [], [], [1, 2, 3], 4, 1.5, MAP {}, NULL, 'n', NULL,
     {'a': NULL, 'b': NULL, 'a b': NULL}, NULL, [], NULL),
    (3, [NULL], [], [NULL], [NULL], [NULL, NULL, NULL], 4, 1.5, MAP {'k': NULL},
     MAP {'k': NULL}, 'n', NULL, {'a': 1, 'b': {'c': NULL}, 'a b': 2}, {'a': NULL}, [NULL], 1)
"""
NESTED = """
list_reverse(l); array_reverse(a); list_sort(ln); list_distinct(v); list_slice(l, 1, 2)
array_slice(a, 1, 2); array_slice(name, 1, 2); list_contains(ln, 1); list_contains(l, NULL)
len(ln); array_length(l); list_grade_up(l); list_element(l, 1); list_extract(v, 1); l[1]; a[1]
list_position(l, 1); list_max(l); list_min(v); list_value(1, 2); list_value(1, 2.5)
list_value(s, 1); list_value(a, a); flatten(ll); flatten([l]); list_append(l, 1)
list_append(l, x); list_append(ln, 1); list_prepend(x, l); list_concat(ln, l); list_concat(a, a)
list_concat(l, NULL); list_intersect(ln, l); list_intersect(l, ln); l[NULL:2]; l[1:NULL]
flatten(aa); list_append(aa, [1, 2]); list_prepend([1, 2], aa); list_concat(aa, aa)
row(st, 1); element_at(m, note); list_has_any(l, ln); array_pop_back(a)
map_keys(m); map_keys(mn); map_values(m); element_at(m, 'k'); element_at(mn, 'k'); m['k']; m['x']
map_extract_value(m, 'k'); map_contains(mn, 'k'); st.a; z.st.a; st.b.c; st['a']; st['a b']
stn.a; struct_extract(st, 'a'); struct_extract_at(st, 1); struct_keys(st); {'x': 1, 'y': name}
struct_pack(x := l); row(1, note); (1, name); struct_extract(row(1, 'a'), 1); {'a b': 1, 'c': m}
{'a': 1}.a; [st]; [{'a b': 1}][1]; current_user; session_user; current_catalog; current_role; user
current_user(); today(); uuid(); version(); current_database(); current_schema(); random(); now()
"""
AGGREGATES = """
arg_max(name, id); arg_min(note, id); arg_max(name, note); any_value(name); any_value(note)
arg_max_null(note, id); arg_min_nulls_last(note, id); first(note); last(note); last(name); mode(note); mode(name); list(note); array_agg(name); list(l)
max(x, 3); min(note, 2); arg_max(name, id, 2); max(x); max(note); max(l); kurtosis(x); entropy(note)
approx_top_k(note, 2); string_agg(note, ','); listagg(name, ','); count(note); stddev_samp(x)
"""

KNOWN_GAPS: dict[str, str] = {}


@pytest.fixture(scope="module")
def conn():
    conn = duckdb.connect()
    conn.execute(SCHEMA)
    conn.execute(ROW)
    yield conn
    conn.close()


def _expected(described: str) -> str | None:
    base = re.split(r"[(\[]", described, maxsplit=1)[0].strip()
    if described.endswith("[]"):
        inner = _expected(described[:-2])
        return f"list[{inner}]" if inner else None
    if described.endswith("]"):
        inner = _expected(described[: described.rindex("[")])
        return f"tuple[{inner}, ...]" if inner else None
    return PYTHON.get(base)


@pytest.mark.parametrize("query", QUERIES)
def test_matches_duckdb(conn, query: str) -> None:
    cursor = conn.execute(query)
    row = cursor.fetchone()
    ours = core.analyze_select(query, dialect="duckdb", schema_sql=SCHEMA)
    assert ours is not None and len(ours) == len(cursor.description), query
    problems = []
    for column, (name, described, *_), value in zip(ours, cursor.description, row, strict=True):
        python_type = column.python_type
        if python_type is None:
            continue
        if not matches(value, python_type):
            problems.append(f"{name}: value {value!r} is not {python_type}")
        expected = _expected(str(described))
        if expected is not None and python_type.removesuffix(" | None") != expected:
            problems.append(f"{name}: {python_type}, DuckDB describes {described} ({expected})")
    if problems and query in KNOWN_GAPS:
        pytest.xfail(KNOWN_GAPS[query])
    assert not problems, f"{query}\n  " + "\n  ".join(problems)


def _calls(text: str) -> list[str]:
    return [call.strip() for line in text.strip().splitlines() for call in line.split(";")]


@pytest.fixture(scope="module")
def nested():
    conn = duckdb.connect()
    conn.execute(NESTED_SCHEMA)
    conn.execute(NESTED_ROWS)
    yield conn
    conn.close()


def _assert_typed_as_duckdb(conn, query: str) -> None:
    cursor = conn.execute(query)
    (_, described, *_) = cursor.description[-1]
    values = [row[-1] for row in cursor.fetchall()]
    ours = core.analyze_select(query, dialect="duckdb", schema_sql=NESTED_SCHEMA)
    assert ours, query
    python_type = ours[-1].python_type
    assert python_type is not None, f"{query}: untyped, DuckDB describes {described}"
    expected = _expected(str(described))
    assert expected in (None, python_type.removesuffix(" | None")), f"{query}: {python_type}"
    for value in values:
        if value is None:
            assert python_type.endswith(" | None"), f"{query}: NULL is not {python_type}"
        else:
            outer = python_type.split("[", 1)[0].removesuffix(" | None")
            assert type(value).__name__ == outer.rsplit(".", 1)[-1], f"{query}: {value!r}"


@pytest.mark.parametrize("call", _calls(NESTED))
def test_nested_calls_match_duckdb(nested, call: str) -> None:
    _assert_typed_as_duckdb(nested, f"SELECT {call} FROM z")


@pytest.mark.parametrize("call", _calls(AGGREGATES))
def test_generic_aggregates_match_duckdb(nested, call: str) -> None:
    _assert_typed_as_duckdb(nested, f"SELECT id, {call} FROM z GROUP BY id")
    _assert_typed_as_duckdb(nested, f"SELECT {call} FROM z")
    _assert_typed_as_duckdb(nested, f"SELECT {call} FROM z WHERE false")
    _assert_typed_as_duckdb(
        nested, f"SELECT {call} FROM z GROUP BY s HAVING max(note) IS NOT NULL"
    )


PROVING = """
list_intersect(l, ln); array_intersect(ln, l); element_at(m, note); map_extract(m, note)
map_contains_entry(m, note, 1); list_resize(l, n); array_resize(ln, n); cast_to_type(n, note)
string_split(name, note); parse_filename(note, true); list_slice(ln, n, 2); list_slice(l, 1, n)
map_keys(mn); map_values(mn); list_contains(ln, n); repeat(note, n)
"""


@pytest.mark.parametrize("column", ["ln", "n", "note", "mn"])
@pytest.mark.parametrize("call", _calls(PROVING))
def test_a_filter_proves_no_more_than_duckdb(nested, call: str, column: str) -> None:
    _assert_typed_as_duckdb(nested, f"SELECT {column} FROM z WHERE {call} IS NOT NULL")


def _script(path: str) -> ModuleType:
    spec = importlib.util.spec_from_file_location(Path(path).stem, ROOT / path)
    assert spec is not None and spec.loader is not None
    module = importlib.util.module_from_spec(spec)
    sys.modules[spec.name] = module
    spec.loader.exec_module(module)
    return module


def test_generated_rules_are_current() -> None:
    outputs, _ = _script("scripts/generate_duckdb_rules.py").generate()
    for output, text in outputs.items():
        assert output.read_text() == text, "run `make generate-duckdb-rules`"


def test_function_catalog_is_current() -> None:
    script = _script("scripts/generate_function_catalog.py")
    text = script.render(
        "duckdb", script.DUCKDB_DOCS, script.DUCKDB_SOURCE, script.duckdb_catalog()
    )
    assert (script.OUTPUT / "duckdb.txt").read_text() == text, (
        "run `uv run python scripts/generate_function_catalog.py duckdb`"
    )


def test_functions_match_duckdb() -> None:
    engine_functions = _script("scripts/compat/engine_functions.py")
    results = engine_functions.compare(engine_functions.DuckDB())
    assert results.mismatch == []
