use crate::common::*;
use ruff_python_ast::Stmt;
use ruff_text_size::Ranged;
use sqlty_python::scopes::{Node, Scan};
use sqlty_python::variants::{Found, Variants};

fn variants(module: &str) -> String {
    let other = Source::new("from psycopg import sql\nX = sql.SQL(\"b\")\n", (3, 14)).unwrap();
    let Stmt::Assign(x) = &other.body()[1] else {
        panic!("an assignment")
    };
    let resolve = |_: &Source, dotted: &str| match dotted {
        "X" | "other.X" => Some((&other, &*x.value)),
        _ => None,
    };
    let text = format!("from psycopg import sql\n{module}\n");
    let source = Source::new(text, (3, 14)).unwrap();
    let scan = Scan::new(source.body());
    let (call, scope) = scan
        .calls
        .iter()
        .find(|(call, _)| {
            call.func
                .as_name_expr()
                .is_some_and(|name| name.id == "run")
        })
        .unwrap();
    let stack: Vec<Node> = scan
        .stack(*scope)
        .iter()
        .map(|at| scan.local(*at))
        .collect();
    let shared = Variants::new(&source);
    match shared.of(
        &stack,
        call.range(),
        &call.arguments.args[0],
        8,
        Some(&resolve),
    ) {
        Some(Found::Variants(found)) => found
            .iter()
            .map(|variant| {
                let lines: Vec<usize> = variant.lines.iter().map(|line| line.line).collect();
                format!("{} {lines:?}", variant.query)
            })
            .collect::<Vec<_>>()
            .join(" | "),
        Some(Found::Unchecked { composed, reason }) => {
            format!("<unchecked composed={composed} reason={reason:?}>")
        }
        None => "<unread>".to_string(),
    }
}

#[rustfmt::skip]
const VARIANTS: &[(&str, &str)] = &[
    ("def f(flag):\n    if flag:\n        x = \"a\"\n    else:\n        x = \"b\"\n    run(\"SELECT \" + x)", "SELECT a [4] | SELECT b [6]"),
    ("def f(flag):\n    a, b = \"x\", \"y\"\n    c, d = [\"x\", \"y\"]\n    [e, g] = (\"x\", \"y\")\n    [h, i] = [\"x\", \"y\"]\n    j, k = \"x\", \"y\", \"z\"\n    l, o.m = \"x\", \"y\"\n    n, *p = \"x\", \"y\"\n    run(\"SELECT \" + a + b + c + d + e + g + h + i + l)", "SELECT xyxyxyxyx []"),
    ("def f(flag):\n    x = \"a\"\n    o.y = 1\n    o[1] = 2\n    g().h = 3\n    (await w).v = 1\n    run(\"SELECT \" + x)", "SELECT a []"),
    ("def f(flag):\n    if (y := flag) and (lambda z: z)(1):\n        x = \"a\"\n    else:\n        x = \"b\"\n    run(\"SELECT \" + x)", "SELECT a [4] | SELECT b [6]"),
    ("async def f(flag):\n    if await flag:\n        x = \"a\"\n    else:\n        x = \"b\"\n    run(\"SELECT \" + x)", "SELECT a [4] | SELECT b [6]"),
    ("def f(flag):\n    import os\n    import a.b as c\n    from m import n\n    def g(): pass\n    class C: pass\n    global G\n    run(\"SELECT \" + (\"a\" if flag else \"b\"))", "SELECT a [9] | SELECT b [9]"),
    ("def f(flag):\n    x = \"a\"\n    def g():\n        nonlocal x\n        x = \"b\"\n    while flag:\n        x = \"c\"\n    run(\"SELECT \" + x)", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    x = \"a\"\n    with open(flag) as y, o:\n        x = \"b\"\n    run(\"SELECT \" + x)", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    x = \"a\"\n    try:\n        x = \"b\"\n    except ValueError as e:\n        x = \"c\"\n    except:\n        x = \"d\"\n    else:\n        x = \"e\"\n    finally:\n        pass\n    run(\"SELECT \" + x)", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    x = \"a\"\n    y = [z for z in flag]\n    w = {z: 1 for z in flag}\n    v = (lambda: 1)\n    run(\"SELECT \" + x)", "SELECT a []"),
    ("def f(kind):\n    match kind:\n        case [1, *rest]:\n            x = \"a\"\n        case {\"k\": 1, **others}:\n            x = \"b\"\n        case Point(x=1) as p:\n            x = \"c\"\n        case 1:\n            x = \"d\"\n        case \"s\" | \"t\":\n            x = \"e\"\n        case _:\n            x = \"f\"\n    run(\"SELECT \" + x)", "SELECT a [5] | SELECT b [7] | SELECT c [9] | SELECT d [11] | SELECT e [13] | SELECT f [15]"),
    ("def f(kind):\n    match flag:\n        case _:\n            y = 1\n    run(\"SELECT \" + kind)", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    x = \"a\"\n    match flag:\n        case 1:\n            pass\n    run(\"SELECT \" + x)", "SELECT a []"),
    ("def f(flag):\n    a = None\n    b = True\n    c = 7\n    d = 1.5\n    e = \"s\"\n    g = b\"x\"\n    h = ...\n    i = [1, \"a\"]\n    j = {\"k\": sql.SQL(\"v\")}\n    k = sql.SQL(\"x\")\n    l = sql.Identifier(\"t\")\n    m = sql.Placeholder(\"p\")\n    n = sql.Composed([k])\n    o = 123456789012345678901234567890\n    if flag:\n        x = sql.SQL(\"a\")\n    else:\n        x = sql.SQL(\"b\")\n    if a is None and b and c and d and e and g and h and i and j and k and l and m and n and o:\n        pass\n    run(sql.SQL(\"{} {} {} {} {} {}\").format(x, k, l, m, n, j[\"k\"]))", "<unchecked composed=true reason=None>"),
    ("def f(flag):\n    j = {\"k\": \"v\", \"k\": \"w\", \"l\": \"u\"}\n    run(\"SELECT \" + j[\"k\"] + j[\"l\"])", "SELECT wu []"),
    ("def f(flag):\n    j = {\"k\": \"v\"}\n    run(\"SELECT \" + j[\"x\"])", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    j = {1: \"v\"}\n    run(\"SELECT \" + j[1])", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    j = {**o}\n    run(\"SELECT \" + j[\"k\"])", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    j = \"s\"\n    run(\"SELECT \" + j[\"k\"])", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    run(\"SELECT \" + 1.5)", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    run(sql.SQL(\"SELECT {}\").format(1.5))", "<unread>"),
    ("def f(flag):\n    run(other.X)", "b []"),
    ("def f(flag):\n    run(sql.SQL(\"SELECT \") + other.X)", "SELECT b []"),
    ("def g(kind: Literal[\"a\", \"b\"]) -> str:\n    return \"SELECT \" + kind\ndef f(flag):\n    run(g(\"a\"))", "SELECT a [3]"),
    ("def g(kind: Literal[\"a\", 1]) -> str:\n    return \"SELECT \" + kind\ndef f(flag):\n    run(g(kind=\"a\"))", "SELECT a [3]"),
    ("def g(kind: Literal[\"a\", \"b\"], n=1) -> str:\n    return \"SELECT \" + kind\ndef f(flag):\n    run(g())", "SELECT a [2, 3] | SELECT b [2, 3]"),
    ("def g(kind: typing.Literal[\"a\"], **kw) -> str:\n    return \"SELECT \" + kind\ndef f(flag):\n    run(g(**flag))", "SELECT a [2, 3]"),
    ("def g(kind: List[\"a\"]) -> str:\n    return \"SELECT \" + kind\ndef f(flag):\n    run(g(\"a\"))", "SELECT a [3]"),
    ("def g(kind) -> str:\n    if kind:\n        return \"SELECT 1\"\n    return \"SELECT 2\"\ndef f(flag):\n    run(g(flag))", "SELECT 1 [4] | SELECT 2 [5]"),
    ("def g(kind) -> str:\n    try:\n        return \"SELECT 1\"\n    except E:\n        return \"SELECT 2\"\ndef f(flag):\n    run(g(flag))", "<unchecked composed=false reason=None>"),
    ("@cache\ndef g() -> str:\n    return \"SELECT 1\"\ndef f(flag):\n    run(g())", "<unchecked composed=false reason=None>"),
    ("def g(kind=flag()) -> str:\n    return \"SELECT \" + kind\ndef f(flag):\n    run(g())", "<unchecked composed=false reason=None>"),
    ("def g(kind: Literal[\"a\"] = (lambda: 1)) -> str:\n    return \"SELECT \" + kind\ndef f(flag):\n    run(g(kind=o))", "SELECT a [2, 3]"),
    ("class C:\n    run(\"SELECT 1\")", "<unchecked composed=false reason=None>"),
    ("run(\"SELECT \" + X)", "<unchecked composed=true reason=None>"),
    ("def f(flag):\n    x = \"a\"\n    if flag:\n        return\n    run(\"SELECT \" + x)", "SELECT a []"),
    ("def f(flag):\n    x = \"a\"\n    for i in flag:\n        x = \"b\"\n    else:\n        x = \"c\"\n    run(\"SELECT \" + x)", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    while flag:\n        x = \"a\"\n    else:\n        x = \"b\"\n    run(\"SELECT \" + x)", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    if flag:\n        x = \"a\"\n    elif flag + 1:\n        x = \"b\"\n    run(\"SELECT \" + x)", "SELECT a [4] | SELECT b [6]"),
    ("def f(flag):\n    x = \"a\"\n    if flag:\n        x += \"b\"\n    x -= \"c\"\n    run(\"SELECT \" + x)", "<unchecked composed=false reason=None>"),
    ("def f(kind):\n    match kind:\n        case \"a\":\n            x = \"a\"\n        case \"b\":\n            x = \"b\"\n    run(\"SELECT \" + x)", "SELECT a [5] | SELECT b [7]"),
    ("def f(kind: Literal[\"a\", \"b\"]):\n    if kind == \"a\":\n        x = \"a\"\n    else:\n        x = \"b\"\n    run(\"SELECT \" + x + kind)", "SELECT aa [4] | SELECT ab [4] | SELECT ba [6] | SELECT bb [6]"),
    ("def f(flag):\n    q = sql.SQL(\"a\")\n    run(q.format())", "a []"),
    ("def f(flag):\n    x = [\"a\"]\n    o.x.append(1)\n    o[0].append(1)\n    g().append(1)\n    (await w).append(1)\n    \"s\".append(1)\n    run(\"SELECT \" + x[0])", "<unchecked composed=false reason=None>"),
    ("def outer():\n    x = \"a\"\n    def f(flag):\n        nonlocal x\n        run(\"SELECT \" + x)", "<unchecked composed=false reason=None>"),
    ("def f(flag: (lambda a: a) = (lambda b: b), other=1):\n    x = \"a\"\n    run(\"SELECT \" + x)", "SELECT a []"),
    ("def f(flag):\n    while flag:\n        run(\"SELECT 1\")", "SELECT 1 []"),
    ("def f(flag):\n    match flag:\n        case 1:\n            run(\"SELECT 1\")", "SELECT 1 []"),
    ("def f(flag):\n    x = \"a\"\n    match flag:\n        case [x]:\n            pass\n    run(\"SELECT \" + x)", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    x = \"a\"\n    if flag:\n        x.append(1)\n    run(\"SELECT \" + x)", "SELECT a []"),
    ("def f(flag):\n    x = \"a\" if flag else \"b\"\n    run(sql.SQL(x))", "a [3] | b [3]"),
    ("def f(flag):\n    run(sql.SQL(1 + 2))", "<unread>"),
    ("def g(kind) -> str:\n    return \"SELECT \" + kind\ndef f(flag):\n    run(g())", "<unchecked composed=false reason=None>"),
    ("from sqlty import SQL\ndef f(flag):\n    x = SQL[tuple[int]](\"SELECT 1\")\n    run(x.format())", "SELECT 1 []"),
    ("def f(flag):\n    a = None\n    b = True\n    c = 7\n    d = 1.5\n    e = \"s\"\n    g = b\"x\"\n    h = ...\n    i = [1, \"a\"]\n    j = {\"k\": \"v\"}\n    o = 123456789012345678901234567890\n    if flag:\n        x = sql.SQL(\"a\")\n    else:\n        x = sql.SQL(\"b\")\n    run(sql.Composed([x, a, b, c, d, e, g, h, i, j, o]))", "<unchecked composed=true reason=None>"),
    ("def f(flag):\n    j = {\"k\": \"v\", \"l\": \"w\"}\n    if flag:\n        x = sql.SQL(\"a\")\n    else:\n        x = sql.SQL(\"b\")\n    run(sql.SQL(\", \").join(j) + x)", "'k', 'l'a [5] | 'k', 'l'b [7]"),
    ("def f(flag):\n    x = \"a\"\n    match flag:\n        case 1:\n            x = \"b\"\n        case Point(y=1, z=[*w]):\n            x = \"c\"\n        case {\"k\": 1, **v}:\n            x = \"d\"\n    run(\"SELECT \" + x)", "SELECT b [6] | SELECT c [8] | SELECT d [10] | SELECT a []"),
    ("def f(flag):\n    if flag:\n        a, b, c, d, e, g, h = None, 7, 1.5, b\"x\", ..., [1], 123456789012345678901234567890\n    else:\n        a, b, c, d, e, g, h = True, 8, 2.5, b\"y\", 1j, [2], 123456789012345678901234567891\n    run(sql.Composed([sql.SQL(\"a\"), a, b, c, d, e, g, h]))", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    if flag:\n        a = False\n    else:\n        a = \"s\"\n    run(sql.Composed([sql.SQL(\"a\"), a]))", "<unchecked composed=false reason=None>"),
    ("def outer(a, b: (lambda x: x) = (lambda y: y), *, c=lambda: 1):\n    def f(flag):\n        run(\"SELECT 1\")", "SELECT 1 []"),
    ("def f(flag):\n    kind = 1 + 2\n    match kind:\n        case \"a\":\n            run(\"SELECT 1\")", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    x = [\"a\"]\n    match flag:\n        case 1:\n            x.append(\"b\")\n    run(\"SELECT \" + x[0])", "<unchecked composed=false reason=None>"),
    ("def g(k):\n    if k:\n        return \"a\"\n    return \"b\"\ndef f(flag):\n    x = g(flag)\n    run(sql.SQL(x))", "a [4] | b [5]"),
    ("def f(flag):\n    j = {\"k\": \"v\"}\n    x = j[\"z\"]\n    run(sql.SQL(x))", "<unchecked composed=false reason=None>"),
    ("def f(flag):\n    if flag:\n        a = sql.Composed([sql.SQL(\"a\"), None, True, False, 7, 123456789012345678901234567890, 1.5, b\"x\", ..., [sql.SQL(\"b\")]])\n    else:\n        a = sql.SQL(\"b\")\n    run(a)", "<unread>"),
    ("def f():\n    q = sql.SQL(\"select {}\").format(x)\n    x = sql.SQL(\"a\")\n    run(q)", "<unchecked composed=true reason=None>"),
    ("Q = sql.SQL(\"a\") if DEBUG else sql.SQL(\"b\")\ndef f():\n    run(sql.SQL(\"select {}\").format(Q))", "<unchecked composed=true reason=None>"),
    ("KIND = {\"a\": \"x\"}[sql.SQL(\"a\")]\ndef f():\n    match KIND:\n        case \"x\":\n            run(\"select 1\")", "<unread>"),
];

#[test]
fn walks_each_path_to_the_queries_a_call_runs() {
    let actual: Vec<(&str, String)> = VARIANTS
        .iter()
        .map(|(module, _)| (*module, variants(module)))
        .collect();
    let expected: Vec<(&str, String)> = VARIANTS
        .iter()
        .map(|(module, text)| (*module, text.to_string()))
        .collect();
    assert_eq!(actual, expected);
}
