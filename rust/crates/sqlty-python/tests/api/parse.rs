use ruff_python_ast::{Expr, Stmt};
use sqlty_python::parse::*;

#[test]
fn rejects_what_ast_rejects() {
    for source in [
        "\u{feff}x = 1\n",
        "x = 'a\0'\n",
        "x = '\\ud800'\n",
        "x = '\\U0000DFFF'\n",
        "x = 1 \\",
        "'doc'\nfrom __future__ import braces\n",
        "from __future__ import barry_as_FLUFL\n",
        &format!("x = {}1{}", "(".repeat(201), ")".repeat(201)),
        &format!("x = {}1{}", "f'{".repeat(150), "}'".repeat(150)),
        "x = f'{x:{y:{z:{w}}}}'\n",
        &format!("x = {}1", "-".repeat(MAX_DEPTH + 1)),
        &format!("if x: pass\n{}", "elif x: pass\n".repeat(MAX_DEPTH)),
    ] {
        assert!(module(source, (3, 14)).is_none(), "{source:.60}");
    }
}

#[test]
fn accepts_what_ast_accepts() {
    for source in [
        "x = 1\nfrom __future__ import braces\n",
        "from __future__ import annotations, division\n",
        "x = '\\\\ud800'[0:0] or '\\u00e9'\n",
        &format!("x = {}1{}", "(".repeat(200), ")".repeat(200)),
        &format!("x = {}1{}", "f'{".repeat(149), "}'".repeat(149)),
        "x = f'{x:{y:{z}}}'\n",
        "x = f'{x:{y:{f'{z:{w}}'}}}'\n",
    ] {
        assert!(module(source, (3, 14)).is_some(), "{source:.60}");
    }
}

#[test]
fn a_source_parses_up_to_max_len() {
    let line = "x = 1\n";
    assert!(module(&line.repeat(MAX_LEN / line.len()), (3, 14)).is_some());
    assert!(module(&line.repeat(MAX_LEN / line.len() + 1), (3, 14)).is_none());
}

#[test]
fn a_source_nested_to_max_len_is_unparsed() {
    for unit in [
        "(",
        "-",
        "not ",
        "-\n",
        "-#\n",
        "a**",
        "lambda:",
        "a if b else ",
        "a.",
        "1+",
    ] {
        let source = format!("x = ({}1)", unit.repeat((MAX_LEN - 7) / unit.len()));
        assert!(module(&source, (3, 14)).is_none(), "{unit}");
    }
}

#[test]
fn syntax_a_version_lacks_is_unparsed() {
    for (source, since) in [
        ("class A[T = int]: pass\n", (3, 13)),
        ("x = t'{y}'\n", (3, 14)),
        ("try: pass\nexcept A, B: pass\n", (3, 14)),
        ("lazy import x\n", (3, 15)),
    ] {
        assert!(module(source, (since.0, since.1 - 1)).is_none(), "{source}");
        assert!(module(source, since).is_some(), "{source}");
    }
}

#[test]
fn newlines_in_strings_read_as_ast_reads_them() {
    let source = "x = (\"\"\"a\r\nb\rc\\r\"\"\"\r\n  'd')\r\n";
    let parsed = module(source, (3, 14)).unwrap();
    let Stmt::Assign(assign) = &parsed.syntax().body[0] else {
        panic!()
    };
    let Expr::StringLiteral(literal) = assign.value.as_ref() else {
        panic!()
    };
    assert_eq!(text(literal, source), "a\nb\nc\rd");
}

#[test]
fn deep_nesting_does_not_overflow() {
    for source in [
        format!("x = {}1{}", "(".repeat(5_000), ")".repeat(5_000)),
        format!("x = {}1", "-".repeat(20_000)),
        format!("x = {}1", "lambda: ".repeat(3_000)),
    ] {
        assert!(module(&source, (3, 14)).is_none());
    }
}

#[test]
fn blocks_nest_up_to_a_hundred_levels() {
    let nested = |levels: usize| {
        let mut source: String = (0..levels)
            .map(|n| format!("{}if x:\n", " ".repeat(n)))
            .collect();
        source.push_str(&format!("{}pass\n", " ".repeat(levels)));
        module(&source, (3, 14)).is_some()
    };
    assert!(nested(99));
    assert!(!nested(100));
}

#[test]
fn an_expression_is_read_as_ast_reads_it_in_eval_mode() {
    let deep = format!("{}1{}", "(".repeat(201), ")".repeat(201));
    let huge = "1".repeat(4301);
    for source in ["a\n  ", &deep, &huge] {
        assert!(expression(source).is_none(), "{source:.60}");
    }
    for source in [&format!("0x{}", "f".repeat(4301)), "a"] {
        assert!(expression(source).is_some(), "{source:.60}");
    }
    assert!(module("f()\nx = 1\n", (3, 14)).is_some());
}

#[test]
fn a_string_may_spell_a_surrogate_in_either_escape() {
    let found: Vec<bool> = ["'\\ud800'", "'\\U0000DC00'", "'\\U0001d800'", "'\\u0041'"]
        .into_iter()
        .map(may_nest_surrogate)
        .collect();
    assert_eq!(found, [true, true, false, false]);
}
