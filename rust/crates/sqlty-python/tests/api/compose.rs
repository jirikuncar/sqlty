use crate::common::*;
use ruff_python_ast::{Expr, Stmt};
use sqlty_python::compose::{render, Rendered, Scan};

fn last_q(body: &[Stmt]) -> Option<&Expr> {
    body.iter().rev().find_map(|stmt| match stmt {
        Stmt::Assign(assign) if matches!(&assign.targets[..], [Expr::Name(name)] if name.id == "q") => {
            Some(&*assign.value)
        }
        Stmt::FunctionDef(function) => last_q(&function.body),
        _ => None,
    })
}

fn rendered(module: &str) -> String {
    let other = Source::new("from psycopg import sql\nX = sql.SQL(\"b\")\n", (3, 14)).unwrap();
    let Stmt::Assign(x) = &other.body()[1] else {
        panic!("an assignment")
    };
    let resolve = |_: &Source, dotted: &str| match dotted {
        "X" | "other.X" => Some((&other, &*x.value)),
        _ => None,
    };
    let text = format!("from psycopg import sql\nimport psycopg\n{module}\n");
    let source = Source::new(text, (3, 14)).unwrap();
    let scan = Scan::new(&source);
    match render(&scan, last_q(source.body()).unwrap(), Some(&resolve)) {
        Some(Rendered::Text(text)) => text,
        Some(Rendered::Unchecked) => "<unchecked>".to_string(),
        Some(Rendered::None) => "<none>".to_string(),
        None => "<unread>".to_string(),
    }
}

#[rustfmt::skip]
const RENDERED: &[(&str, &str)] = &[
    ("o.x[0] = 1\nq = sql.SQL(\"a\")", "a"),
    ("import other\nq = other.X", "b"),
    ("global p\np = sql.SQL(\"a\")\nq = sql.Composed([p])", "a"),
    ("from other import X\nq = sql.Composed([X])", "b"),
    ("q = sql.Composed([Y])", "<unchecked>"),
    ("X = 1\nX = 2\nq = sql.Composed([X])", "<unchecked>"),
    ("def f(X):\n    q = sql.Composed([X])", "<unchecked>"),
    (r#"q = sql.Placeholder("n", "s")"#, r#"%(n)s"#),
    (r#"q = sql.SQL("a{{b}}".format())"#, r#"a{b}"#),
    (r#"q = psycopg.Connection("a")"#, r#"<none>"#),
    (r#"q = sql.SQL(other.Y)"#, r#"<unchecked>"#),
    (r#"q = "abc""#, r#"<none>"#),
    ("import psycopg.sql as s\nq = s.SQL(\"a\")", "a"),
    ("x = sql.SQL(\"a\")\nq = x", "a"),
    ("x = sql.SQL(\"a\")\nx = sql.SQL(\"b\")\nq = x", "<none>"),
    ("x = [sql.SQL(\"a\")]\nx.append(sql.SQL(\"b\"))\nq = sql.Composed(x)", "<unchecked>"),
    ("x = [sql.SQL(\"a\")]\nx.copy()\no.x.append(1)\nq = sql.Composed(x)", "a"),
    ("x = [sql.SQL(\"a\")]\nx[0] = sql.SQL(\"b\")\nq = sql.Composed(x)", "<unchecked>"),
    ("x: sql.SQL = sql.SQL(\"a\")\nq = x", "a"),
    ("x = sql.SQL(\"a\")\ndef f(x):\n    q = x", "<none>"),
    ("x = sql.SQL(\"a\")\ndef f():\n    q = x", "a"),
    ("def f():\n    x = sql.SQL(\"a\")\n    def g():\n        q = x", "a"),
    ("x = sql.SQL(\"a\")\n@decorator\ndef f():\n    x = sql.SQL(\"b\")\n    q = x", "b"),
    ("x = sql.SQL(\"a\")\n@decorator\nasync def f():\n    x = sql.SQL(\"b\")\n    q = x", "b"),
    ("x = sql.SQL(\"a\")\n@decorator\nasync  \\\n def f():\n    q = x", "a"),
    ("x = sql.SQL(\"a\")\nf = lambda x: x\ny = lambda: 1\nq = x", "a"),
    ("for x in []: pass\nq = sql.SQL(x)", "<unchecked>"),
    (r#"q = sql.SQL("x")"#, r#"x"#),
    (r#"q = sql.Identifier("a", 'b"c')"#, r#""a"."b""c""#),
    (r#"q = sql.Placeholder()"#, r#"%s"#),
    (r#"q = sql.Placeholder("n")"#, r#"%(n)s"#),
    (r#"q = sql.Placeholder("n", "b")"#, r#"%(n)b"#),
    (r#"q = sql.Placeholder(format="t")"#, r#"%t"#),
    (r#"q = sql.Placeholder("n", "x")"#, r#"<none>"#),
    (r#"q = sql.Placeholder("n", 1)"#, r#"<none>"#),
    (r#"q = sql.Placeholder("a)b")"#, r#"<none>"#),
    (r#"q = sql.Placeholder(1)"#, r#"<none>"#),
    (r#"q = sql.Placeholder("a", "s", "x")"#, r#"<none>"#),
    (r#"q = sql.Placeholder(nope="a")"#, r#"<none>"#),
    (r#"q = sql.Placeholder("a", name="b")"#, r#"<none>"#),
    (r#"q = sql.Composed([sql.SQL("a = "), None, sql.SQL(", "), True, sql.SQL(", "), False, sql.SQL(", "), 12, sql.SQL(", "), "it's", sql.SQL(", "), "a\\b"])"#, r#"a = NULL, true, false, 12, 'it''s',  E'a\\b'"#),
    (r#"q = sql.Composed([sql.SQL("a = "), "a\0b"])"#, r#"<unread>"#),
    (r#"q = sql.Composed([sql.SQL("a = "), 1.5])"#, r#"<unread>"#),
    (r#"q = sql.Composed([sql.SQL("a = "), 123456789012345678901234567890])"#, r#"<unread>"#),
    (r#"q = sql.Composed("ab")"#, r#"'a''b'"#),
    (r#"q = sql.Composed(b"ab")"#, r#"<unread>"#),
    (r#"q = sql.Composed(1)"#, r#"<none>"#),
    (r#"q = sql.Composed(seq=[sql.SQL("a")])"#, r#"a"#),
    (r#"q = sql.SQL(1)"#, r#"<none>"#),
    (r#"q = sql.SQL(obj="x")"#, r#"x"#),
    (r#"q = sql.Identifier()"#, r#"<none>"#),
    (r#"q = sql.Identifier("a", x="b")"#, r#"<none>"#),
    (r#"q = sql.Identifier(1)"#, r#"<none>"#),
    (r#"q = sql.Literal(1)"#, r#"$0"#),
    (r#"q = sql.SQL("COMMENT ON TABLE t IS {}").format(sql.Literal("a"))"#, r#"COMMENT ON TABLE t IS NULL"#),
    (r#"q = sql.SQL("SELECT a is not {}, not {}").format(sql.Literal(None), sql.Literal(True))"#, r#"SELECT a is not NULL, not $0"#),
    (r#"q = sql.SQL("a") + sql.SQL("b")"#, r#"ab"#),
    (r#"q = sql.SQL("a") + sql.Composed([sql.SQL("b")])"#, r#"ab"#),
    (r#"q = sql.SQL("a") + "b""#, r#"<none>"#),
    (r#"q = sql.SQL("x" + "y")"#, r#"xy"#),
    (r#"q = sql.SQL(1 + 2)"#, r#"<unread>"#),
    (r#"q = sql.Composed([b"a" + b"b"])"#, r#"<unread>"#),
    (r#"q = sql.Composed([[1] + [2]])"#, r#"<unread>"#),
    (r#"q = sql.Composed([sql.SQL("x")] + [sql.SQL("y")])"#, r#"xy"#),
    (r#"q = sql.SQL("{}}").format(sql.SQL("a"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{").format(sql.SQL("a"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{{x}}")"#, r#"{{x}}"#),
    (r#"q = sql.SQL("{{x}}").format()"#, r#"{x}"#),
    (r#"q = sql.SQL("}}").format()"#, r#"}"#),
    (r#"q = sql.SQL("{a{b}").format(a=sql.SQL("a"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{0[1]}").format([sql.SQL("a"), sql.SQL("b")])"#, r#"<none>"#),
    (r#"q = sql.SQL("{a!r}").format(a=sql.SQL("x"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{a:>3}").format(a=sql.SQL("x"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{a!r:>3}").format(a=sql.SQL("x"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{a!").format(a=sql.SQL("x"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{a!rx}").format(a=sql.SQL("x"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{a!r").format(a=sql.SQL("x"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{a:{b}}").format(a=sql.SQL("x"), b=1)"#, r#"<none>"#),
    (r#"q = sql.SQL("{a:").format(a=sql.SQL("x"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{a").format(a=sql.SQL("x"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{0}{1}").format(sql.SQL("a"), sql.SQL("b"))"#, r#"ab"#),
    (r#"q = sql.SQL("{}{0}").format(sql.SQL("a"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{0}{}").format(sql.SQL("a"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{١}").format(sql.SQL("a"))"#, r#"<unread>"#),
    (r#"q = sql.SQL("{9999999999999999999999}").format(sql.SQL("a"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{}").format()"#, r#"<none>"#),
    (r#"q = sql.SQL("{a}").format(b=sql.SQL("x"))"#, r#"<none>"#),
    (r#"q = sql.SQL("a{}b").format(sql.SQL("x"))"#, r#"axb"#),
    (r#"q = sql.SQL("{} {}".format(None, True))"#, r#"None True"#),
    (r#"q = sql.SQL("{}{}{}".format(False, 7, 1.5))"#, r#"False71.5"#),
    (r#"q = sql.SQL("{}".format(float("inf")))"#, r#"<unchecked>"#),
    (r#"q = sql.SQL("{a}{b}".format(a="x", b=1e400))"#, r#"xinf"#),
    (r#"q = sql.SQL("{a}{b}".format(a="x", b=-1e400))"#, r#"<unchecked>"#),
    (r#"q = sql.SQL("{.x}".format(1))"#, r#"<unread>"#),
    (r#"q = sql.SQL("{[0]}".format([1]))"#, r#"<unread>"#),
    (r#"q = sql.SQL("{!r}".format(1))"#, r#"<unread>"#),
    (r#"q = sql.SQL("{:3}".format(1))"#, r#"<unread>"#),
    (r#"q = sql.SQL("{١}".format(1))"#, r#"<unread>"#),
    (r#"q = sql.SQL("{}{0}".format(1))"#, r#"<none>"#),
    (r#"q = sql.SQL("{0}{}".format(1))"#, r#"<none>"#),
    (r#"q = sql.SQL("{0}{1}".format("a", "b"))"#, r#"ab"#),
    (r#"q = sql.SQL("{}".format(b"x"))"#, r#"<unread>"#),
    (r#"q = sql.SQL("{}".format())"#, r#"<none>"#),
    (r#"q = sql.SQL("{a}".format(b=1))"#, r#"<none>"#),
    (r#"q = sql.SQL("{9999999999999999999999}".format(1))"#, r#"<none>"#),
    (r#"q = sql.SQL("}".format())"#, r#"<none>"#),
    (r#"q = sql.SQL("{}".format("a"))"#, r#"a"#),
    (r#"q = sql.SQL(", ").join([sql.SQL("a"), sql.SQL("b")])"#, r#"a, b"#),
    (r#"q = sql.SQL(", ").join("ab")"#, r#"'a', 'b'"#),
    (r#"q = sql.SQL(", ").join({"a": 1})"#, r#"<unchecked>"#),
    (r#"q = sql.SQL(", ").join(sql.Composed([sql.SQL("a"), sql.SQL("b")]))"#, r#"a, b"#),
    (r#"q = sql.SQL(", ").join(b"ab")"#, r#"<unread>"#),
    (r#"q = sql.SQL(", ").join(1)"#, r#"<none>"#),
    (r#"q = sql.SQL(", ").join(seq=[sql.SQL("a")])"#, r#"a"#),
    (r#"q = sql.SQL(", ").join()"#, r#"<none>"#),
    (r#"q = sql.SQL(", ".join(["a", "b"]))"#, r#"a, b"#),
    (r#"q = sql.SQL(", ".join("ab"))"#, r#"a, b"#),
    (r#"q = sql.SQL(", ".join([1]))"#, r#"<none>"#),
    (r#"q = sql.SQL(", ".join(sql.Composed([sql.SQL("a")])))"#, r#"<none>"#),
    (r#"q = sql.SQL(", ".join(sql.Composed([])))"#, r#""#),
    (r#"q = sql.SQL(", ".join(["a"], x=1))"#, r#"<none>"#),
    (r#"q = sql.SQL(", ".join())"#, r#"<none>"#),
    (r#"q = sql.SQL(", ".join(iterable=["a"]))"#, r#"<none>"#),
    (r#"q = sql.SQL(1 .format())"#, r#"<none>"#),
    (r#"q = sql.SQL("a").as_string(None)"#, r#"<none>"#),
    (r#"q = sql.SQL("a").format(*[])"#, r#"<unchecked>"#),
    (r#"q = sql.SQL("a").format(**{})"#, r#"<unchecked>"#),
    (r#"q = sql.SQL(...)"#, r#"<none>"#),
    (r#"q = sql.SQL(1j)"#, r#"<none>"#),
    (r#"q = sql.Composed([sql.SQL("a"), ...])"#, r#"<unread>"#),
    (r#"q = sql.SQL("a" + 1)"#, r#"<none>"#),
    (r#"q = sql.Composed([*[sql.SQL("a")]])"#, r#"<unchecked>"#),
    (r#"q = sql.SQL((("a")))"#, r#"a"#),
    (r#"q = sql.SQL(x)"#, r#"<unchecked>"#),
    (r#"q = psycopg.sql.SQL("a")"#, r#"a"#),
    (r#"q = sql.Composed((sql.SQL("a"), sql.Identifier("t")))"#, r#"a"t""#),
    (r#"q = sql.SQL("").format()"#, r#""#),
    (r#"q = sql.Composed([sql.SQL("a")]) + sql.Composed([sql.SQL("b")])"#, r#"ab"#),
    (r#"q = sql.SQL("a" + sql.SQL("b"))"#, r#"<none>"#),
    (r#"q = sql.SQL("{}").format(sql.Placeholder("x"))"#, r#"%(x)s"#),
    (r#"q = f(sql.SQL("a"))"#, r#"<none>"#),
    (r#"q = sql.SQL("a").upper()"#, r#"<none>"#),
    (r#"q = sql.Identifier("t").format()"#, r#"<none>"#),
];

#[test]
fn renders_a_composition_as_psycopg_does() {
    let actual: Vec<(&str, String)> = RENDERED
        .iter()
        .map(|(expr, _)| (*expr, rendered(expr)))
        .collect();
    let expected: Vec<(&str, String)> = RENDERED
        .iter()
        .map(|(expr, text)| (*expr, text.to_string()))
        .collect();
    assert_eq!(actual, expected);
    let deep = format!("q = sql.SQL({})", ["\"a\""; 70].join(" + "));
    assert_eq!(rendered(&deep), "<unchecked>");
}
