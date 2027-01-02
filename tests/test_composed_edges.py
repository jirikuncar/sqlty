from __future__ import annotations

from collections.abc import Callable

import pytest

from sqlty.core import HelperIndex, ParsedSource, Settings, check_source
from tests._timing import best_of

SCHEMA = "CREATE TABLE t (id INTEGER NOT NULL, note TEXT);"
RULES = {"dynamic-query": "warn", "unchecked-query": "warn"}
HEAD = """\
import psycopg
from psycopg import sql
from typing import Annotated, Literal
from sqlty import SQL

def run[T](q: Annotated[str, SQL], t: type[T] = int, params=None) -> list[T]: ...

"""


def found(body: str) -> list[tuple[int, str, str]]:
    diagnostics = check_source(
        HEAD + body, Settings(schema_sql=SCHEMA, rules=RULES, query_variants=64)
    )
    line = HEAD.count("\n")
    return [(d["line"] - line, d["rule"], d["message"]) for d in diagnostics]


def test_format_without_fields_keeps_the_declared_params():
    body = """\
BY_ID = SQL[int, tuple[int]]("SELECT id FROM t WHERE id = %s")
def f():
    run(BY_ID.format(), int, ("x",))
"""
    assert found(body) == [(3, "param-type-mismatch", "parameter 1 expects int, got str")]


@pytest.mark.parametrize(("prefix", "variants"), [("", 2), ("U", 2), ("u", 4)])
def test_only_a_lowercase_u_prefix_tells_conditions_apart(prefix, variants):
    body = f"""\
def f(other):
    a = "SELECT id" if other == "a" else "SELECT 1"
    b = " FROM t" if other == {prefix}"a" else ""
    run(a + b, int)
"""
    assert len(found(body)) == (variants == 4)


def test_placeholder_format_must_be_a_plain_str():
    body = """\
def f():
    fmt = SQL[int]("s")
    run(sql.SQL("SELECT id FROM t WHERE id = {}").format(sql.Placeholder("x", fmt)), int)
"""
    assert [rule for _, rule, _ in found(body)] == ["unchecked-query"]


def test_infinite_float_is_formatted_as_inf():
    body = 'def f():\n    run("SELECT id FROM t WHERE id = {}".format(1e999), int)\n'
    assert found(body) == [(2, "unknown-column", "column `inf` does not exist in `t`")]


def test_field_named_with_another_digit_is_not_read_as_a_keyword():
    body = 'def f():\n    run("SELECT {١} FROM t".format("id", "nope"), int)\n'
    assert [rule for _, rule, _ in found(body)] == ["unchecked-query"]


def test_bare_generator_argument_spans_the_parentheses():
    source = HEAD + "def f(other):\n    run(q for q in other)\n"
    (diagnostic,) = check_source(source, Settings(schema_sql=SCHEMA, rules=RULES))
    assert source[diagnostic["start"] : diagnostic["end"]] == "(q for q in other)"


def _names(prefix: str, count: int) -> list[str]:
    return [f"{prefix}{i}" for i in range(count)]


def _build(count: int, *body: str) -> str:
    flags = [f"{name}: bool" for name in _names("f", count)]
    params = [f"{name}: Literal['0', '1']" for name in _names("p", count) + _names("z", count)]
    lines = "".join(f"    {line}\n" for line in body)
    return f"def build({', '.join(flags + params)}):\n{lines}"


def _branches(count: int) -> list[str]:
    flags = enumerate(_names("f", count))
    return ["q = ''", *(f"if {flag}: q += ' {i}'" for i, flag in flags)]


def _sum(prefix: str, count: int) -> str:
    return " + ".join(_names(prefix, count))


def _nested_helpers(count: int) -> str:
    calls = "d(c) + (" * count + "d(c)" + ")" * count
    return f"def d(c):\n    return '' if c else ' '\n\ndef build(c):\n    run({calls})\n"


def _equal_arms(count: int) -> str:
    arms = ", ".join(f"sql.SQL('') if {flag} else sql.SQL('')" for flag in _names("f", count))
    return f"sql.SQL('SELECT 1{'{}' * count}').format({arms})"


def _equal_branches(count: int) -> list[str]:
    return ["q = ''", *(f"if {flag}: q += ''" for flag in _names("f", count))]


def _fan(count: int, innermost: str = "''") -> str:
    helpers = [f"def h0(c: str):\n    return {innermost}\n"]
    for level in range(1, 8):
        calls = " + ".join([f"h{level - 1}(c)"] * count)
        helpers.append(f"def h{level}(c):\n    return {calls}\n")
    return "\n".join([*helpers, "def build(c: str):\n    run(h7(c))\n"])


def _cases(count: int) -> str:
    cases = [f"    case {i}: q += ' c{i}'" for i in range(count)]
    return _build(12, *_branches(12), "match f0:", *cases, "run(q)")


MULTIPLYING: dict[str, tuple[Callable[[int], str], int, int]] = {
    "sum": (lambda n: _build(n, f"run({_sum('p', n)})"), 13, 16),
    "two sums": (
        lambda n: _build(n, f"a = {_sum('p', n)}", f"b = {_sum('z', n)}", "run(a + b)"),
        6,
        8,
    ),
    "branches then +=": (
        lambda n: _build(n, *_branches(n), f"q += {_sum('p', n)}", "run(q)"),
        6,
        8,
    ),
    "branches then sum": (lambda n: _build(n, *_branches(n), f"run(q + {_sum('p', n)})"), 6, 8),
    "nested helpers": (_nested_helpers, 10, 14),
    "equal arms of a format": (lambda n: _build(n, f"run({_equal_arms(n)})"), 14, 18),
    "equal branches then sum": (
        lambda n: _build(n, *_equal_branches(n), f"run(q + {_sum('p', n)})"),
        7,
        9,
    ),
    "helpers of helpers": (_fan, 4, 6),
    "helpers of a dynamic helper": (lambda n: _fan(n, "c"), 5, 8),
    "cases after branches": (_cases, 10, 40),
}


@pytest.mark.timing
@pytest.mark.parametrize(("source", "small", "large"), MULTIPLYING.values(), ids=MULTIPLYING)
def test_many_variants_are_counted_in_linear_time(
    source: Callable[[int], str], small: int, large: int
):
    assert best_of(found, source(large)) < 4 * best_of(found, source(small)) + 0.005


@pytest.mark.parametrize("earlier", [[], ["run(q)"]])
def test_an_earlier_call_does_not_change_which_queries_are_checked(earlier: list[str]):
    helper = "def h(text):\n    return text\n\n"
    calls = ["q += h(' ')"] * 150
    body = helper + _build(6, *_branches(6), *calls, *earlier, *calls, "run('SELECT nope' + q)")
    assert found(body)[-1][1] == "unknown-column"


@pytest.mark.parametrize("earlier", [[], ["run(q)"], ["q += ''"]])
def test_an_earlier_statement_does_not_count_for_the_match_holding_the_query(earlier: list[str]):
    cases = [f"    case '{i}': pass" for i in range(3)]
    last = ["    case 'x':", "        q = ''", "        run('SELECT nope' + q)"]
    body = "C = 'x'\n" + _build(
        12, *_branches(12), "q += C + C", *earlier, "match C:", *cases, *last
    )
    assert found(body)[-1][1] == "unknown-column"


def _check_constants(count: int) -> float:
    parts = "".join(f"C{i} = 'SELECT id FROM t WHERE id = {i}'\n" for i in range(10 * count))
    calls = "".join(f"def f{i}():\n    run(parts.C{i}, int)\n" for i in range(count))
    app = "from db import run\nimport parts\n" + calls
    index = HelperIndex()
    for name, text in (("db", HEAD), ("parts", parts), ("app", app)):
        index.add(name, ParsedSource(text, name))
    settings = Settings(schema_sql=SCHEMA, helpers=index)
    assert check_source(ParsedSource(app, "app"), settings) == []
    return best_of(lambda text: check_source(ParsedSource(text, "app"), settings), app)


@pytest.mark.timing
def test_constants_of_a_large_module_are_read_once():
    assert _check_constants(400) < 24 * _check_constants(50) + 0.005
