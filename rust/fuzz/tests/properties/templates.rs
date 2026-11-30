//! `--sql` t-strings read in Rust (`sqlty_python::templates`): in modules Python compiles,
//! each query holds one `%s` per parameter type, whatever fields, specs, conversions and
//! concatenations the t-strings hold.

use proptest::prelude::*;
use regex::Regex;
use std::sync::LazyLock;

use crate::draw::{check, Draw};
use crate::python;

static MARKER: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^\s*--\s?sql(?:\s|$)").expect("a regex"));

const FIELDS: &[&str] = &[
    "{n}", "{s:b}", "{x:t}", "{1}", "{'a'}", "{n=:s}", "{n=}", "{n!r}", "{n:{w}}", "{n:}", "{ n }",
    "{(n, s)}",
];
const TEXT: &[&str] = &["SELECT ", "%", " AND ", "\\n", "{{", "}}", "é", "\n"];

fn template(d: &mut Draw<'_>) -> String {
    let parts: Vec<String> = (0..d.int(1, 2))
        .map(|i| {
            let quote = d.pick(&["\"\"\"", "'''"]);
            let head = if i == 0 && d.bool() { "--sql\n" } else { "" };
            let body: String = d
                .list(0, 5, |d| {
                    let parts = if d.bool() { FIELDS } else { TEXT };
                    d.pick(parts)
                })
                .concat();
            format!(
                "{}{quote}{head}{body}{quote}",
                d.pick(&["t", "T", "rt", "Tr"])
            )
        })
        .collect();
    format!("({})", parts.join(" "))
}

#[test]
fn template_queries_hold_one_placeholder_per_parameter() {
    let case = |d: &mut Draw<'_>| {
        let mut lines = vec!["n = 1".to_string(), "s: str = f()".to_string()];
        for _ in 0..d.int(1, 4) {
            let text = template(d);
            match d.int(0, 2) {
                0 => lines.extend(["def f(n: float, w):".into(), format!("    q = {text}")]),
                1 => lines.extend([
                    "class C:".into(),
                    "    def m(self, s: bytes):".into(),
                    format!("        q = {text}"),
                ]),
                _ => lines.push(format!("q = {text}")),
            }
        }
        lines.push(String::new());
        lines
            .join("\n")
            .replace('\n', d.pick(&["\n", "\r\n", "\r"]))
    };
    check(case, |source| {
        let script = format!("compile({}, '<module>', 'exec')", python::literal(&source));
        if python::run(&script).is_err() {
            return Ok(());
        }
        for found in sqlty_python::templates::templates(&source).unwrap_or_default() {
            let Some(query) = found.query.filter(|query| MARKER.is_match(query)) else {
                continue;
            };
            prop_assert_eq!(
                query.matches("%s").count(),
                found.params.len(),
                "{}",
                source
            );
        }
        Ok(())
    });
}
