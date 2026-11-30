//! What Rust reads of a module (`sqlty_python::module::facts`) against Python's `ast`: called
//! names and attributes, imports, `typing` aliases and the `X[Any](...)` calls of wrappers, in
//! modules nesting imports, driver bindings and calls in every block kind.

use proptest::prelude::*;

use crate::draw::{check, Draw};
use crate::python;

const ORACLE: &str = r#"
import ast, itertools, json

TYPING = frozenset({"typing", "typing_extensions"})
WRAPPERS = ("SQL", "sqlty.SQL", "Q", "x.SQL")

def imports(tree):
    return [node for node in ast.walk(tree) if isinstance(node, ast.Import | ast.ImportFrom)]

def typing_aliases(tree):
    aliases = {}
    for node in imports(tree):
        if isinstance(node, ast.ImportFrom):
            if node.module in TYPING:
                aliases |= {a.asname or a.name: a.name for a in node.names}
        else:
            aliases |= {a.asname or a.name: a.name for a in node.names if a.name in TYPING}
    return aliases

def typing_name(node, aliases):
    if isinstance(node, ast.Name):
        return aliases.get(node.id)
    if (
        isinstance(node, ast.Attribute)
        and isinstance(node.value, ast.Name)
        and aliases.get(node.value.id) in TYPING
    ):
        return node.attr
    return None

def is_any(node, aliases):
    if isinstance(node, ast.Constant) and isinstance(node.value, str):
        try:
            node = ast.parse(node.value, mode="eval").body
        except (SyntaxError, ValueError):
            return False
    if (
        isinstance(node, ast.Subscript)
        and typing_name(node.value, aliases) == "Annotated"
        and isinstance(node.slice, ast.Tuple)
    ):
        return is_any(node.slice.elts[0], aliases)
    return typing_name(node, aliases) == "Any"

def any_calls(tree, text, wrapper):
    aliases = typing_aliases(tree)
    starts = [0, *itertools.accumulate(map(len, text.encode().splitlines(keepends=True)))]
    offsets = []
    for call in ast.walk(tree):
        if not isinstance(call, ast.Call) or not isinstance(call.func, ast.Subscript):
            continue
        if not is_any(call.func.slice, aliases):
            continue
        name = ast.unparse(call.func.value)
        if name == wrapper or name.endswith(f".{wrapper}"):
            offsets.append(starts[call.func.value.lineno - 1] + call.func.value.col_offset)
    return sorted(offsets)

def same(text, rust):
    try:
        tree = ast.parse(text)
    except (SyntaxError, ValueError):
        return
    assert rust is not None, "ruff rejects what ast parses"
    names, attributes, found, calls, aliases = rust
    every = [node for node in ast.walk(tree) if isinstance(node, ast.Call)]
    assert names == sorted({c.func.id for c in every if isinstance(c.func, ast.Name)}), names
    assert attributes == sorted(
        {c.func.attr for c in every if isinstance(c.func, ast.Attribute)}
    ), attributes
    assert found == [
        [alias.asname or alias.name, alias.name, None, 0]
        if isinstance(node, ast.Import)
        else [alias.asname or alias.name, alias.name, node.module or "", node.level]
        for node in imports(tree)
        for alias in node.names
    ], found
    assert dict(aliases) == typing_aliases(tree), aliases
    for wrapper in WRAPPERS:
        offsets = [o for o, name in calls if name == wrapper or name.endswith(f".{wrapper}")]
        assert offsets == any_calls(tree, text, wrapper), (wrapper, offsets)
"#;

/// Python's reading of `text` is what Rust reads.
fn same(text: &str) -> Result<(), TestCaseError> {
    let rust = sqlty_python::module::facts(text).map(|found| {
        let imports: Vec<_> = found
            .imports
            .into_iter()
            .map(|i| (i.local, i.original, i.module, i.level))
            .collect();
        (
            found.names,
            found.attributes,
            imports,
            found.any_calls,
            found.typing_aliases,
        )
    });
    let rust = serde_json::to_string(&rust).expect("JSON");
    let script = format!(
        "{ORACLE}\nsame({}, json.loads({}))\n",
        python::literal(text),
        python::literal(&rust)
    );
    python::run(&script).map_err(|error| TestCaseError::fail(format!("{error}\nRust: {rust}")))
}

const IMPORTS: &[&str] = &[
    "from typing import Any",
    "from typing import Any as A",
    "from typing import List as A",
    "from typing_extensions import Annotated as Ann, Any",
    "from typing import Annotated",
    "import typing as t",
    "import typing_extensions as t",
    "import os as t",
    "from m import run as r, fetch",
    "from . import run",
    "from .m import run as A",
    "from .typing import Any",
    "import psycopg",
    "import sqlite3",
    "import asyncpg, aiosqlite",
    "from sqlty.drivers.psycopg import execute, scalar",
    "from sqlty.drivers import psycopg as h",
    "from sqlty import SQL",
    "from datetime import date",
    "import datetime as dt",
    "from uuid import UUID as U",
];
const SLICES: &[&str] = &[
    "Any",
    "A",
    "t.Any",
    "'Any'",
    "\"A\"",
    "' Any'",
    "'t.Any'",
    "'Any'  'x'",
    "List",
    "int",
    "Ann[Any, 1]",
    "Annotated[A, 'x']",
    "t.Annotated[t.Any, 1]",
    "Annotated[int, Any]",
    "Annotated[Any]",
    "'Annotated[Any, 1]'",
    "tuple[Any]",
    "Any | None",
    "'('",
];
const CALLEES: &[&str] = &[
    "SQL",
    "sqlty.SQL",
    "Q",
    "x.SQL",
    "f().SQL",
    "a[0].SQL",
    "x.y.SQL",
    "(SQL)",
];
const BINDINGS: &[&str] = &[
    "conn = psycopg.connect('')",
    "conn = await psycopg.AsyncConnection.connect('')",
    "c = sqlite3.connect('db')",
    "c = aiosqlite.connect('db')",
    "cur = conn.cursor()",
    "cur = c.cursor()",
    "pool = asyncpg.create_pool()",
    "x: sqlite3.Cursor",
    "x: 'psycopg.Cursor' = f()",
    "q = 'SELECT ?, ?'",
    "q = '--sql\\nSELECT %(a)s'",
    "q = SQL[int]('SELECT $1')",
    "q = sqlty.SQL[int]('SELECT 1', x)",
    "q = 'a' 'b'",
    "q, r = 'SELECT 1', 2",
    "d: date = date(2020, 1, 1)",
    "d = dt.datetime(1, 2, 3)",
    "d: 'U'",
    "n = 1",
    "n = int(s)",
    "n: list = []",
    "for c in y: pass",
    "c += 1",
    "(conn := psycopg.connect())",
    "w = [cur for cur in y]",
    "with sqlite3.connect('') as w, psycopg.connect() as (a, b): pass",
    "try: pass\nexcept E as conn: pass",
    "import sqlite3 as conn",
    "def cur(): pass",
    "class c: q = 'x'",
];
const RECEIVERS: &[&str] = &["conn", "c", "cur", "pool", "w", "x", "a", "q"];
const METHODS: &[&str] = &[
    "execute",
    "executemany",
    "fetch",
    "fetchmany",
    "fetchval",
    "execute_fetchall",
    "cursor",
];
const QUERIES: &[&str] = &[
    "'SELECT ?'",
    "q",
    "SQL[int]('SELECT $1, $2')",
    "sqlty.SQL[T]('x')",
    "f'x'",
    "b'x'",
    "('a'  'b')",
    "r",
    "*a",
];
const ARGUMENTS: &[&str] = &[
    "",
    ", (1, 'a')",
    ", [n, d, None]",
    ", {'a': -1, 'b': 1.5, 'c': True}",
    ", {'a': 1, **k}",
    ", {1: 2}",
    ", n",
    ", 'ab'",
    ", d",
    ", b'x'",
    ", [(1,), (2, 'a')]",
    ", ((n,), [*a], m)",
    ", params=(1,)",
    ", parameters=[1]",
    ", *a",
    ", **k",
    ", args=[(1,)]",
    ", dt.date(1, 2, 3)",
    ", (*a,)",
    ", (-True, +2, -1.5, 1j, -1j, --1)",
    ", {1, 2}, frozenset()",
    ", [x for x in y]",
    ", [None, None]",
    ", [[1], [2]]",
    ", f'{n}'",
    ", ...",
    ", U(x), date.today(), dt.time()",
    ", 1, 'a', d",
];
const HELPERS: &[&str] = &[
    "execute",
    "scalar",
    "h.execute",
    "h.scalar",
    "psycopg.execute",
];
const HELPER_ARGUMENTS: &[&str] = &[
    "",
    ", (1,)",
    ", int",
    ", n",
    ", int, (1,)",
    ", params={'a': 1}",
    ", int, params=n",
    ", **k",
    ", [1], [2]",
];
const CALLS: &[&str] = &[
    "run(1)",
    "r(x)",
    "fetch()",
    "db.fetch_all(q)",
    "x.y.run()",
    "f()(1)",
    "(lambda: r())()",
];
const BLOCKS: &[&str] = &[
    "if", "try", "def", "async", "lambda", "class", "with", "for", "match",
];

fn driver_call(d: &mut Draw<'_>) -> String {
    if d.bool() {
        let (receiver, method) = (d.pick(RECEIVERS), d.pick(METHODS));
        let (query, arguments) = (d.pick(QUERIES), d.pick(ARGUMENTS));
        format!(
            "{}{receiver}.{method}({query}{arguments})",
            d.pick(&["", "await "])
        )
    } else {
        let (helper, query) = (d.pick(HELPERS), d.pick(QUERIES));
        format!("{helper}(conn, {query}{})", d.pick(HELPER_ARGUMENTS))
    }
}

fn expression(d: &mut Draw<'_>) -> String {
    if d.bool() {
        format!(
            "{}[{}]('--sql\\nSELECT 1')",
            d.pick(CALLEES),
            d.pick(SLICES)
        )
    } else {
        d.pick(CALLS).to_string()
    }
}

fn binding(d: &mut Draw<'_>) -> Vec<String> {
    d.pick(BINDINGS).split('\n').map(String::from).collect()
}

fn statement(d: &mut Draw<'_>) -> Vec<String> {
    vec![match d.int(0, 7) {
        0 => d.pick(IMPORTS).to_string(),
        1 => format!("q = {}", expression(d)),
        2 => format!("v = f'{{{}}}'", expression(d)),
        3 => format!("w = [{} for _ in y]", expression(d)),
        4 => "s = 'žluťoučký kůň'  # ünïcode".into(),
        5 => return binding(d),
        6 => driver_call(d),
        _ => format!("v = [{} for _ in y]", driver_call(d)),
    }]
}

fn driver_statement(d: &mut Draw<'_>) -> Vec<String> {
    if d.bool() {
        binding(d)
    } else {
        vec![driver_call(d)]
    }
}

fn wrap(body: Vec<String>, kind: &str) -> Vec<String> {
    let inner: Vec<String> = if body.is_empty() {
        vec!["    pass".into()]
    } else {
        body.iter().map(|line| format!("    {line}")).collect()
    };
    let lines = |parts: &[&[String]]| parts.concat();
    let s = |text: &str| vec![text.to_string()];
    match kind {
        "if" => lines(&[&s("if c:"), &inner, &s("elif d:"), &inner, &s("else:"), &inner]),
        "try" => lines(&[&s("try:"), &inner, &s("except E:"), &inner, &s("finally:"), &inner]),
        "def" => lines(&[&s("@deco(run(1))"), &s("def f(a=r()):"), &inner]),
        "async" => lines(&[
            &s("@deco(conn.execute('SELECT 1'))"),
            &s("async def g(cur: psycopg.Cursor, /, n: int, *a: sqlite3.Connection, k: 'date' = d, **kw):"),
            &inner,
        ]),
        "lambda" => lines(&[&s("v = lambda conn=c: conn.execute('SELECT ?', (1,))"), &body]),
        "class" => lines(&[&s("class C:"), &inner]),
        "match" => {
            let arm: Vec<String> = inner.iter().map(|line| format!("    {line}")).collect();
            lines(&[&s("match x:"), &s("    case 1:"), &arm])
        }
        "with" => lines(&[&s("with r() as w:"), &inner]),
        _ => lines(&[&s("for i in y:"), &inner, &s("else:"), &inner]),
    }
}

/// Blocks of up to `leaves` lists of up to `width` statements, nested in `kinds` at most
/// [`DEPTH`] deep, as a block may repeat its body three times.
fn block(
    d: &mut Draw<'_>,
    (leaves, depth): (&mut usize, usize),
    shape: (usize, &[&str]),
    statement: fn(&mut Draw<'_>) -> Vec<String>,
) -> Vec<String> {
    if *leaves <= 1 || depth == DEPTH || d.int(0, 2) == 0 {
        *leaves = leaves.saturating_sub(1);
        return d.list(1, shape.0, statement).concat();
    }
    let body = block(d, (leaves, depth + 1), shape, statement);
    let kind = d.pick(shape.1);
    let mut out = wrap(body, kind);
    out.extend(block(d, (leaves, depth), shape, statement));
    out
}

const DEPTH: usize = 4;

fn module(lines: Vec<String>, newline: &str) -> String {
    (lines.join("\n") + "\n").replace('\n', newline)
}

#[test]
fn module_facts_are_what_ast_reads() {
    let case = |d: &mut Draw<'_>| {
        let lines = block(d, (&mut 12, 0), (4, BLOCKS), statement);
        module(lines, d.pick(&["\n", "\r\n", "\r"]))
    };
    check(case, |text| same(&text));
}

#[test]
fn module_facts_of_driver_calls_are_what_ast_reads() {
    let case = |d: &mut Draw<'_>| {
        let mut lines: Vec<String> = d
            .subset(&IMPORTS[IMPORTS.len() - 10..], 1, 5)
            .into_iter()
            .map(String::from)
            .collect();
        lines.extend(block(d, (&mut 10, 0), (6, &BLOCKS[..8]), driver_statement));
        module(lines, d.pick(&["\n", "\r\n", "\r"]))
    };
    check(case, |text| same(&text));
}
