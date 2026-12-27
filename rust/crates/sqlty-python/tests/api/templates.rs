use crate::common::*;
use sqlty_python::rewriter::rewrite_source_with;
use sqlty_python::templates::*;

#[test]
fn queries_and_types() {
    let source = "def f(n: int):\n    q = t\"--sql\\nSELECT {n}, {x:b}, 5%\" t'{n=:s}'\n\
                      r = t\"{n!r}\"\nw = t\"{n:{w}}\"\nv = t\"{n:}\"\n";
    let found = templates(source, (3, 14)).unwrap();
    let queries: Vec<_> = found.iter().map(|t| t.query.as_deref()).collect();
    assert_eq!(
        queries,
        [Some("--sql\nSELECT %s, %s, 5%%n=%s"), None, None, None]
    );
    assert_eq!(
        (found[0].params.iter())
            .map(|param| (param.kind.as_deref(), param.non_null))
            .collect::<Vec<_>>(),
        [(Some("int"), true), (None, false), (Some("int"), true)]
    );
    assert_eq!((found[0].line, found[1].line), (2, 3));
}

#[test]
fn newlines_read_as_ast_reads_them() {
    let found = templates("q = t\"\"\"--sql\r\nSELECT {1}\r\n\"\"\"\r\n", (3, 14)).unwrap();
    assert_eq!(found[0].query.as_deref(), Some("--sql\nSELECT %s\n"));
    assert_eq!(found[0].span, (4, 30));
}

#[test]
fn a_debug_field_blocks_the_query_and_a_comparison_does_not() {
    let options = Options {
        dialect: "postgres".parse().unwrap(),
        schema: None,
        style: style_or_default(None),
        untyped: false,
        own: Vec::new(),
    };
    let rewritten = |field: &str| {
        let source = format!("q = t\"--sql\\nSELECT {{{field}}}::INTEGER AS n\"\n");
        rewrite_source_with(&source, &options, false) != source
    };
    for field in ["x=", "x = "] {
        assert!(!rewritten(field), "{field}");
    }
    for field in ["a == b", "a <= b", "f(a=1)"] {
        assert!(rewritten(field), "{field}");
    }
}
