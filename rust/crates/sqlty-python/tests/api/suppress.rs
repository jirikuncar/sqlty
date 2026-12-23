use crate::common::*;
use sqlty_python::rows::Reported;
use sqlty_python::suppress::*;
use sqlty_sql::analyzer::statement_ranges;
use std::ops::Range;

fn diag(rule: Rule, line: usize, span: Range<usize>) -> Diagnostic {
    Diagnostic {
        rule,
        message: String::new(),
        severity: Severity::Error,
        line,
        span,
        fix: Vec::new(),
        related: Vec::new(),
    }
}

fn reported(rule: Rule, line: usize, span: Range<usize>) -> Reported {
    Reported {
        diagnostic: diag(rule, line, span),
        redundant: None,
    }
}

#[test]
fn a_named_ignore_suppresses_its_rule_without_unused_ignore() {
    let source = Source::new("q = 1  # sqlty: ignore[select-star]\n", (3, 14)).unwrap();
    let reported = reported(Rule::SelectStar, 1, 0..1);
    let rules = only(&[Rule::SelectStar]);
    assert!(apply(&ignores(&source), vec![reported], &rules).is_empty());
}

#[test]
fn a_crashed_module_reports_no_unused_ignore() {
    let source = Source::new("q = 1  # sqlty: ignore[select-star]\n", (3, 14)).unwrap();
    let reported = reported(Rule::InternalError, 1, 0..0);
    let rules = only(&[Rule::InternalError, Rule::UnusedIgnore]);
    let kept = apply(&ignores(&source), vec![reported], &rules);
    assert_eq!(kept.len(), 1);
    assert_eq!(kept[0].diagnostic.rule, Rule::InternalError);
}

fn lines_and_rules(found: &[Ignore]) -> Vec<(usize, Option<Vec<&str>>)> {
    found
        .iter()
        .map(|ignore| {
            let rules = ignore
                .rules
                .as_ref()
                .map(|rules| rules.iter().map(String::as_str).collect());
            (ignore.line, rules)
        })
        .collect()
}

#[test]
fn a_source_that_does_not_parse_keeps_every_comment_the_lexer_finds() {
    let text = "# note\nx = (  # sqlty: ignore\ny = $  # sqlty: ignore[a]\nz = '# sqlty: ignore\n";
    assert!(Source::new(text, (3, 14)).is_none());
    let found = unparsed_ignores(text);
    assert_eq!(lines_and_rules(&found), [(2, None), (3, Some(vec!["a"]))]);
    assert_eq!(&text[found[0].span.0..found[0].span.1], "# sqlty: ignore");
    assert!(unparsed_ignores("x = (\n").is_empty());
}

#[test]
fn sql_comments_suppress_on_their_line() {
    let text =
        "-- name: a\nSELECT 1; -- sqlty: ignore[x, y ]\r\n--sqlty:ignore\r-- sqlty: ignored\nSELECT 2;\n";
    let found = sql_ignores(text, &[]);
    assert_eq!(
        lines_and_rules(&found),
        [(2, Some(vec!["x", "y"])), (3, None)]
    );
    assert_eq!(&text[found[1].span.0..found[1].span.1], "--sqlty:ignore");
    assert!(sql_ignores("SELECT 1", &[]).is_empty());
    let unclosed = sql_ignores("-- sqlty: ignore[x\r-- sqlty: ignore[y]\n", &[]);
    assert_eq!(
        lines_and_rules(&unclosed),
        [(1, None), (2, Some(vec!["y"]))]
    );

    let rules = only(&[Rule::SelectStar, Rule::UnusedIgnore]);
    let kept = apply_sql(&found, vec![diag(Rule::SelectStar, 5, 0..1)], &rules);
    let messages: Vec<_> = kept.iter().map(|found| found.message.as_str()).collect();
    assert_eq!(
        messages,
        [
            "'-- sqlty: ignore[x]' suppresses no diagnostic",
            "'-- sqlty: ignore[y]' suppresses no diagnostic",
        ]
    );
}

fn covers(text: &str) -> Vec<(usize, usize)> {
    sql_ignores(text, &[])
        .iter()
        .map(|ignore| (ignore.line, ignore.covers))
        .collect()
}

#[test]
fn a_sql_comment_alone_on_its_line_covers_the_next_statement() {
    assert_eq!(covers("-- sqlty: ignore\nSELECT 1;\n"), [(1, 2)]);
    assert_eq!(
        covers("-- sqlty: ignore[a]\n-- sqlty: ignore[b]\nSELECT 1;\n"),
        [(1, 3), (2, 3)]
    );
    assert_eq!(
        covers("-- sqlty: ignore\n-- name: q\n-- error: x\nSELECT 1;"),
        [(1, 4)]
    );
    assert_eq!(covers("-- sqlty: ignore\n\nSELECT 1;\n"), [(1, 1)]);
    assert_eq!(covers("-- sqlty: ignore\n  \t\nSELECT 1;\n"), [(1, 1)]);
    assert_eq!(covers("SELECT 1;\n-- sqlty: ignore\n"), [(2, 2)]);
    assert_eq!(covers("SELECT 1;\n-- sqlty: ignore\n-- note"), [(2, 2)]);
    assert_eq!(covers("-- sqlty: ignore\r\nSELECT 1;\r\n"), [(1, 2)]);
    assert_eq!(covers("\t-- sqlty: ignore\n\tSELECT 1;\n"), [(1, 2)]);
    assert_eq!(
        covers("SELECT 'é\u{1F600}'; -- sqlty: ignore\nSELECT 1;"),
        [(1, 1)]
    );
    assert_eq!(covers("  -- sqlty: ignore\r\n\tSELECT 1;"), [(1, 2)]);
    assert_eq!(covers("SELECT 1; -- sqlty: ignore\nSELECT 2;"), [(1, 1)]);
    assert_eq!(
        covers("-- sqlty: ignore[a]\nSELECT 1; -- sqlty: ignore[b]\n"),
        [(1, 2), (2, 2)]
    );
    assert_eq!(
        covers("-- sqlty: ignore\nSELECT 1;\n-- sqlty: ignore\n\nSELECT 2;"),
        [(1, 2), (3, 3)]
    );
    assert_eq!(covers("-- sqlty: ignore\rSELECT 1;\nSELECT 2;"), [(1, 2)]);
    assert_eq!(covers("SELECT 1;\r-- sqlty: ignore\nSELECT 2;"), [(2, 3)]);
    assert_eq!(
        covers("SELECT 1;\r\r-- sqlty: ignore[a]\nSELECT 2;"),
        [(3, 4)]
    );
    assert_eq!(
        covers("-- name: a\n/* x\ry */\n-- sqlty: ignore[select-star]\nSELECT * FROM users;\n"),
        [(4, 5)]
    );
    let many = "-- sqlty: ignore\n".repeat(1000) + "SELECT 1;";
    assert!(covers(&many).iter().all(|&(_, covered)| covered == 1001));
}

fn ranges(text: &str) -> Vec<(usize, usize, usize)> {
    let statements = statement_ranges(text, "postgres");
    sql_ignores(text, &statements)
        .iter()
        .map(|ignore| (ignore.line, ignore.covers, ignore.through))
        .collect()
}

#[test]
fn a_sql_comment_alone_on_its_line_covers_the_statement_below_it() {
    assert_eq!(
        ranges("-- sqlty: ignore\nSELECT id\nFROM nope\n;\nSELECT 2;"),
        [(1, 2, 3)]
    );
    assert_eq!(
        ranges("-- sqlty: ignore\n/* why */\n  /**/\nSELECT id\nFROM nope;"),
        [(1, 4, 5)]
    );
    assert_eq!(ranges("-- sqlty: ignore\n/* a */ SELECT\n1;"), [(1, 2, 3)]);
    assert_eq!(
        ranges("-- sqlty: ignore\n/* a */ */\nSELECT 1;"),
        [(1, 2, 3)]
    );
    assert_eq!(ranges("-- sqlty: ignore\n/*/\nSELECT 1;"), [(1, 2, 2)]);
    assert_eq!(
        ranges("-- sqlty: ignore\nSELECT 1; SELECT\n2;\nSELECT 3;"),
        [(1, 2, 3)]
    );
    assert_eq!(
        ranges("SELECT a,\n-- sqlty: ignore\nb\nFROM t;"),
        [(2, 3, 3)]
    );
    assert_eq!(ranges("SELECT a -- sqlty: ignore\nFROM t;"), [(1, 1, 1)]);
    let text = "-- sqlty: ignore[unknown-table]\nSELECT id\nFROM nope;\n";
    let diagnostic = diag(Rule::UnknownTable, 3, 22..26);
    let statements = statement_ranges(text, "postgres");
    let rules = only(&[Rule::UnknownTable, Rule::UnusedIgnore]);
    let kept = apply_sql(&sql_ignores(text, &statements), vec![diagnostic], &rules);
    assert!(kept.is_empty(), "{kept:?}");
}

#[test]
fn a_second_comment_for_one_statement_is_unused() {
    let text = "-- sqlty: ignore[select-star]\nSELECT * FROM t; -- sqlty: ignore[select-star]\n";
    let diagnostic = diag(Rule::SelectStar, 2, 0..1);
    let rules = only(&[Rule::SelectStar, Rule::UnusedIgnore]);
    let kept = apply_sql(&sql_ignores(text, &[]), vec![diagnostic], &rules);
    let [unused] = kept.as_slice() else {
        panic!("{kept:?}");
    };
    assert_eq!((unused.rule, unused.line), (Rule::UnusedIgnore, 2));
}

#[test]
fn fixes_skip_suppressed_lines_and_the_strings_of_helper_calls() {
    let ignores = [
        Ignore {
            line: 1,
            covers: 1,
            through: 1,
            rules: None,
            span: (0, 1),
        },
        Ignore {
            line: 2,
            covers: 2,
            through: 2,
            rules: Some(vec!["select-star".to_string()]),
            span: (0, 1),
        },
    ];
    let found = suppressed(&ignores, [(1, 3)]);
    assert_eq!(found[&1], None);
    assert_eq!(
        found[&2],
        Some(vec!["select-star".to_string(), "stale-rewrite".to_string()])
    );
    assert_eq!(found[&3], Some(vec!["stale-rewrite".to_string()]));
}

fn added(text: &str, lines: &[(usize, &[&'static str])], sql: bool) -> (String, Vec<usize>) {
    let rules = lines
        .iter()
        .map(|(line, names)| (*line, names.iter().copied().collect()))
        .collect();
    add_ignores(text, &rules, sql)
}

#[test]
fn adds_merges_and_places_ignore_comments() {
    let text = "a = 1\nb = 2  # sqlty: ignore[x]\nc = 3  # noqa\nd = 4  # sqlty: ignore\ne = \"\"\"\n\"\"\"\nf = 1 + \\\n  2\n";
    let lines: &[(usize, &[&str])] = &[
        (1, &["b", "a"]),
        (2, &["y", "x"]),
        (3, &["z"]),
        (4, &["w"]),
        (5, &["v"]),
        (7, &["u"]),
    ];
    assert_eq!(
        added(text, lines, false),
        (
            "a = 1  # sqlty: ignore[a, b]\nb = 2  # sqlty: ignore[x, y]\nc = 3  # sqlty: ignore[z]  # noqa\nd = 4  # sqlty: ignore\ne = \"\"\"\n\"\"\"\nf = 1 + \\\n  2\n".to_string(),
            vec![5, 7]
        )
    );
    let sql = "SELECT 1; -- note\nSELECT 2; -- sqlty: ignore[x]\nSELECT 3; -- sqlty: ignore\n";
    let lines: &[(usize, &[&str])] = &[(1, &["a"]), (2, &["y"]), (3, &["z"])];
    assert_eq!(
        added(sql, lines, true),
        (
            "SELECT 1; -- note  -- sqlty: ignore[a]\nSELECT 2; -- sqlty: ignore[x, y]\nSELECT 3; -- sqlty: ignore\n".to_string(),
            vec![]
        )
    );
}

#[test]
fn leaves_lines_inside_strings_and_type_comments_alone() {
    let text = "q = f\"\"\"--sql\n{c}\n\"\"\"\nr = 1  # type: ignore[x]\ns = 1  # C:\\tmp\\\n";
    let lines: &[(usize, &[&str])] = &[(1, &["a"]), (4, &["b"]), (5, &["c"])];
    assert_eq!(
        added(text, lines, false),
        (
            text.replace("s = 1  # C", "s = 1  # sqlty: ignore[c]  # C"),
            vec![1, 4]
        )
    );
    let sql = "SELECT 'a\nb';\nCREATE FUNCTION f() AS $$\nSELECT 1\n$$;\n/* x\ny */ SELECT 2;\n";
    let lines: &[(usize, &[&str])] = &[(1, &["a"]), (3, &["b"]), (6, &["c"])];
    assert_eq!(added(sql, lines, true), (sql.to_string(), vec![1, 3, 6]));
    let quoted = "SELECT 'a', '-- sqlty: ignore[x]';\nSELECT 1 AS \"-- sqlty: ignore[x]\";\nSELECT 'b'; -- sqlty: ignore[x]\n";
    let lines: &[(usize, &[&str])] = &[(1, &["a"]), (2, &["a"]), (3, &["a"])];
    let expected = quoted.replace("'b'; -- sqlty: ignore[x]", "'b'; -- sqlty: ignore[a, x]");
    assert_eq!(added(quoted, lines, true), (expected, vec![1, 2]));
}

#[test]
fn go_comments_suppress_on_their_line_and_unknown_rules_stay() {
    let comments = [
        (1, "// sqlty: ignore[unknown-table, select-star]"),
        (2, "//sqlty:ignore"),
        (3, "// sqlty: ignored"),
        (4, "/* sqlty: ignore */"),
    ];
    let found = [
        (1, "unknown-table"),
        (2, "select-star"),
        (2, "not-a-rule"),
        (3, "unknown-table"),
    ];
    let rules = only(&[Rule::UnknownTable, Rule::SelectStar, Rule::UnusedIgnore]);
    let (kept, unused) = apply_go(&comments, &found, &rules);
    assert_eq!(kept, [2, 3]);
    let unused: Vec<_> = unused
        .iter()
        .map(|found| (found.span.start, found.message.as_str()))
        .collect();
    assert_eq!(
        unused,
        [(
            0,
            "'// sqlty: ignore[select-star]' suppresses no diagnostic"
        )]
    );
}
