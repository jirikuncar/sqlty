use crate::common::*;
use sqlty_python::fixer::*;
use sqlty_python::rewriter::Suppressed;

fn fix(source: &str) -> String {
    let options = Options::new("postgres", None, None, false).unwrap();
    fix_source(source, &options, &RuleConfig::default(), &Suppressed::new())
}

#[test]
fn test_types_updated_and_imports_added() {
    let user = "from sqlty import SQL\nq = SQL[User](\"--sql\\nSELECT 1::INTEGER\")";
    #[rustfmt::skip]
    let cases = [
        ("from sqlty import SQL\nq = SQL[tuple[str]](\"--sql\\nSELECT 1::INTEGER\")",
         "from sqlty import SQL\nq = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER\")"),
        ("q = SQL[tuple[str]](\"--sql\\nSELECT 1::INTEGER \"\n  \"AS n\")",
         "q = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER \"\n  \"AS n\")"),
        ("q = SQL[tuple[str]](\"\"\"--sql\nSELECT 1::INTEGER AS n\"\"\"  # c\n)",
         "q = SQL[tuple[int]](\"\"\"--sql\nSELECT 1::INTEGER AS n\"\"\"  # c\n)"),
        (user, user),
        ("from sqlty import SQL\nq = SQL[tuple[str]](\"--sql\\nSELECT now()\")",
         "import datetime\nfrom sqlty import SQL\nq = SQL[tuple[datetime.datetime]](\"--sql\\nSELECT now()\")"),
        ("from sqlty import SQL\r\nq = SQL[tuple[str]](\"--sql\\nSELECT now()\")\r\n",
         "import datetime\r\nfrom sqlty import SQL\r\nq = SQL[tuple[datetime.datetime]](\"--sql\\nSELECT now()\")\r\n"),
    ];
    for (source, fixed) in cases {
        assert_eq!(fix(source), fixed, "{source}");
    }
}

#[test]
fn test_inline_comment_only_in_plain_strings() {
    assert_eq!(
        fix(r#"a = "--sql SELECT 1::INTEGER"
b = f"--sql SELECT 1""#),
        r#"from sqlty import SQL
a = SQL[tuple[int]]("--sql\nSELECT 1::INTEGER")
b = f"--sql SELECT 1""#
    );
}

#[test]
fn test_mysql_markers_fixed_in_plain_literals() {
    let source = r#"a = "--sql\nSELECT 1"
b = """  --sql
SELECT 1"""
c = f"--sql\nSELECT 1"
d = "--sql SELECT 1""#;
    let fixed = r#"a = "-- sql\nSELECT 1"
b = """  -- sql
SELECT 1"""
c = f"--sql\nSELECT 1"
d = "--sql SELECT 1""#;
    let options = Options::new("mysql", None, None, false).unwrap();
    let rules = RuleConfig::from_overrides(Some(
        [
            ("stale-rewrite".to_string(), "ignore".to_string()),
            ("inline-sql-comment".to_string(), "ignore".to_string()),
        ]
        .into(),
    ))
    .unwrap();
    assert_eq!(
        fix_source(source, &options, &rules, &Suppressed::new()),
        fixed
    );
}

#[test]
fn a_module_that_does_not_parse_keeps_what_its_ignore_comments_suppress() {
    let options = Options::new("postgres", None, None, false).unwrap();
    let fix = |source: &str| fix_module(source, None, &options, &RuleConfig::default(), None, None);
    let query = "q = SQL[tuple[str]](\"--sql\\nSELECT 1::INTEGER\")";
    let ignored = format!("{query}  # sqlty: ignore\nx = (\n");
    assert_eq!(fix(&ignored), ignored);
    assert_eq!(
        fix(&format!("{query}\nx = (\n")),
        "q = SQL[tuple[int]](\"--sql\\nSELECT 1::INTEGER\")\nx = (\n"
    );
}
