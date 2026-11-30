//! `psycopg.sql` compositions rendered in Rust (`sqlty_python::compose`) and by psycopg:
//! each `run(...)` argument of a generated module is also evaluated with the real
//! `psycopg.sql` classes against the module constants, and where both render, the SQL must
//! match. Rust renders every `sql.Literal(...)` as `NULL`, so those are left out.

use proptest::prelude::*;
use ruff_python_ast::visitor::{walk_expr, Visitor};
use ruff_python_ast::Expr;
use ruff_text_size::Ranged;
use sqlty_python::compose::{render, Rendered, Scan};
use sqlty_python::types::symbols::Source;

use crate::draw::{check, Draw};
use crate::engine::VERSION;
use crate::python;

const HEAD: &str = "import psycopg
from psycopg import sql
from psycopg import sql as s, pq
from psycopg.sql import SQL, Identifier as Ident, Literal, Placeholder, Composed
TABLE = \"users\"
PARTS = [sql.Identifier(\"a\"), sql.Identifier(\"b\")]
COLS = sql.SQL(\", \").join(PARTS)
TWICE = \"x\"
TWICE = \"y\"
names = [\"a\"]
names.append(\"b\")
";
const ATOMS: &[&str] = &[
    "'a'",
    "'it''s'",
    "'a\\\\b'",
    "''",
    "'{}'",
    "'{} {}'",
    "'{0} {1}'",
    "'{a} {b}'",
    "'{0} {}'",
    "'{} {0}'",
    "'{{}}'",
    "'{'",
    "'}'",
    "'{a!r}'",
    "'{a:>3}'",
    "'{:}'",
    "'{a.b}'",
    "'{a[0]}'",
    "'{ }'",
    "', '",
    "'é'",
    "'%s'",
    "'a)'",
    "'s'",
    "'b'",
    "1",
    "0",
    "1.5",
    "True",
    "None",
    "b'x'",
    "...",
    "2j",
    "12345678901234567890123",
    "TABLE",
    "PARTS",
    "COLS",
    "TWICE",
    "names",
    "local",
    "param",
    "unknown",
    "pq.Format",
    "f'{param}'",
    "-1",
];
const CALLEES: &[&str] = &[
    "sql.SQL",
    "SQL",
    "s.SQL",
    "psycopg.sql.SQL",
    "sql.Identifier",
    "Ident",
    "sql.Literal",
    "Literal",
    "sql.Placeholder",
    "Placeholder",
    "sql.Composed",
    "Composed",
    "sql.Other",
    "str",
];
const KEYWORDS: &[&str] = &["a", "b", "obj", "seq", "name", "format"];
const SQL_CLASSES: &[&str] = &["sql.SQL", "SQL", "s.SQL", "psycopg.sql.SQL"];

/// `(args, kwargs)` joined into a call's argument list.
fn arguments(d: &mut Draw<'_>, mut item: impl FnMut(&mut Draw<'_>) -> String) -> String {
    let mut parts = d.list(0, 3, &mut item);
    for keyword in d.subset(KEYWORDS, 0, 2) {
        parts.push(format!("{keyword}={}", item(d)));
    }
    parts.join(", ")
}

/// Any expression over the atoms, most of which psycopg rejects.
fn wild(d: &mut Draw<'_>, leaves: &mut usize) -> String {
    if *leaves <= 1 || d.int(0, 2) == 0 {
        *leaves = leaves.saturating_sub(1);
        return d.pick(ATOMS).to_string();
    }
    match d.int(0, 6) {
        0 => {
            let callee = d.pick(CALLEES);
            format!("{callee}({})", arguments(d, |d| wild(d, leaves)))
        }
        1 => {
            let receiver = wild(d, leaves);
            let name = d.pick(&["format", "join", "strip"]);
            format!("{receiver}.{name}({})", arguments(d, |d| wild(d, leaves)))
        }
        2 => format!("{} + {}", wild(d, leaves), wild(d, leaves)),
        3 => format!("[{}]", d.list(0, 3, |d| wild(d, leaves)).join(", ")),
        4 => format!("({},)", wild(d, leaves)),
        5 => format!("[*{}]", wild(d, leaves)),
        _ => format!("{} * 2", wild(d, leaves)),
    }
}

fn text(d: &mut Draw<'_>, leaves: &mut usize) -> String {
    if *leaves <= 1 || d.int(0, 2) == 0 {
        *leaves = leaves.saturating_sub(1);
        return match d.int(0, ATOMS.len() / 2) {
            0 => d
                .pick(&["TABLE", "'SELECT {} FROM {}'", "'a = {a}'"])
                .to_string(),
            _ => d.pick(&ATOMS[..25]).to_string(),
        };
    }
    let inner = text(d, leaves);
    match d.int(0, 4) {
        0 => format!("{inner} + {}", text(d, leaves)),
        1 => format!(
            "{inner}.format({})",
            d.list(0, 2, |d| text(d, leaves)).join(", ")
        ),
        2 => format!("{inner}.format(a={}, b=1)", text(d, leaves)),
        3 => format!(
            "{inner}.join([{}])",
            d.list(0, 3, |d| text(d, leaves)).join(", ")
        ),
        _ => format!("{inner}.join({})", text(d, leaves)),
    }
}

fn template(d: &mut Draw<'_>) -> String {
    format!("{}({})", d.pick(SQL_CLASSES), text(d, &mut 4))
}

fn part(d: &mut Draw<'_>, leaves: &mut usize) -> String {
    match d.int(0, 4) {
        0 | 1 => composition(d, leaves),
        2 => text(d, &mut 4),
        _ => d.pick(&["1", "None", "True", "1.5", "[1]"]).to_string(),
    }
}

/// Expressions that mostly build a composition, some with a part gone wrong.
fn composition(d: &mut Draw<'_>, leaves: &mut usize) -> String {
    if *leaves <= 1 || d.int(0, 2) == 0 {
        *leaves = leaves.saturating_sub(1);
        return match d.int(0, 8) {
            0 | 1 => template(d),
            2 => format!(
                "sql.Identifier({})",
                d.list(1, 2, |d| text(d, &mut 4)).join(", ")
            ),
            3 => format!("Ident({})", text(d, &mut 4)),
            4 => format!("sql.Literal({})", wild(d, &mut 6)),
            5 => d
                .pick(&[
                    "sql.Placeholder()",
                    "Placeholder('n')",
                    "sql.Placeholder('n', 't')",
                ])
                .to_string(),
            6 => format!(
                "sql.Placeholder(name={}, format={})",
                text(d, &mut 4),
                text(d, &mut 4)
            ),
            _ => d
                .pick(&[
                    "COLS",
                    "local",
                    "param",
                    "PARTS",
                    "sql.SQL(', ').join(PARTS)",
                ])
                .to_string(),
        };
    }
    let parts = |d: &mut Draw<'_>, leaves: &mut usize| d.list(0, 3, |d| part(d, leaves)).join(", ");
    match d.int(0, 8) {
        0 => format!("{}.format({})", template(d), parts(d, leaves)),
        1 => {
            let (t, a, b, c) = (
                template(d),
                part(d, leaves),
                part(d, leaves),
                part(d, leaves),
            );
            format!("{t}.format({a}, a={b}, b={c})")
        }
        2 => format!("{}.join([{}])", template(d), parts(d, leaves)),
        3 => format!("{}.join(({},))", template(d), part(d, leaves)),
        4 => format!("{}.join({})", template(d), composition(d, leaves)),
        5 => format!("{} + {}", composition(d, leaves), composition(d, leaves)),
        6 => format!("{} + {}", composition(d, leaves), part(d, leaves)),
        7 => format!("sql.Composed([{}])", parts(d, leaves)),
        _ => format!("Composed({})", part(d, leaves)),
    }
}

fn expression(d: &mut Draw<'_>) -> String {
    if d.int(0, 3) == 0 {
        wild(d, &mut 6)
    } else {
        composition(d, &mut 6)
    }
}

fn module(d: &mut Draw<'_>) -> String {
    let lines: String = d
        .list(1, 4, |d| format!("    run({})\n", expression(d)))
        .concat();
    format!(
        "{HEAD}def build(param, other={}):\n    local = {}\n{lines}run({})\n{}",
        expression(d),
        expression(d),
        expression(d),
        d.pick(&["", "local = 1\n", "def param(): ...\n", "TABLE = 'again'\n"])
    )
}

struct Runs<'a>(Vec<&'a Expr>);

impl<'a> Visitor<'a> for Runs<'a> {
    fn visit_expr(&mut self, expr: &'a Expr) {
        if let Expr::Call(call) = expr {
            if let (Expr::Name(name), Some(first)) =
                (call.func.as_ref(), call.arguments.args.first())
            {
                if name.id.as_str() == "run" {
                    self.0.push(first);
                }
            }
        }
        walk_expr(self, expr);
    }
}

const PSYCOPG: &str = r#"
import json
scope = {}
exec(HEAD, scope)
for expression, rust in json.loads(CASES):
    try:
        expected = eval(expression, dict(scope)).as_string(None)
    except Exception:
        continue
    if isinstance(expected, str):
        assert rust == expected, (expression, rust, expected)
"#;

#[test]
fn compositions_render_as_psycopg_does() {
    check(module, |source| {
        let Some(parsed) = Source::new(source.as_str(), VERSION) else {
            return Ok(());
        };
        let scan = Scan::new(&parsed);
        let mut runs = Runs(Vec::new());
        runs.visit_body(parsed.body());
        let cases: Vec<(&str, String)> = runs
            .0
            .into_iter()
            .filter_map(|arg| {
                let expression = &source[arg.range()];
                match render(&scan, arg, None) {
                    Some(Rendered::Text(text)) if !expression.contains("Literal") => {
                        Some((expression, text))
                    }
                    _ => None,
                }
            })
            .collect();
        if cases.is_empty() {
            return Ok(());
        }
        let cases = serde_json::to_string(&cases).expect("JSON");
        let script = PSYCOPG
            .replace("HEAD", &python::literal(HEAD))
            .replace("CASES", &python::literal(&cases));
        python::run(&script).map_err(|error| TestCaseError::fail(format!("{error}\n{source}")))
    });
}
