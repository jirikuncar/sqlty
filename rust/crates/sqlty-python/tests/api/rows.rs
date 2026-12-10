use crate::common::*;
use sqlty_python::rows::{check, Settings};

fn found(text: &str) -> Vec<String> {
    let (schema, _) = sqlty_sql::analyzer::load_schema_with_skipped(
        "CREATE TABLE t (a INT NOT NULL);",
        "postgres",
    );
    let options = Options::new("postgres", Some(&schema), None, false).unwrap();
    let rules = RuleConfig::default();
    let coerce = HashSet::new();
    let settings = Settings {
        options: &options,
        rules: &rules,
        index: None,
        module: None,
        coerce: &coerce,
    };
    let source = Arc::new(Source::new(text, (3, 14)).unwrap());
    check(&source, &settings)
        .diagnostics
        .into_iter()
        .map(|reported| {
            format!(
                "{}:{} {}",
                reported.diagnostic.line,
                reported.diagnostic.rule.name(),
                reported.diagnostic.message
            )
        })
        .collect()
}

#[test]
fn rows_are_checked_only_where_a_wrapped_query_names_a_class() {
    let head = "from typing import Literal, TypedDict\nfrom sqlty import SQL\n";
    for text in [
        "x = 1\n".to_string(),
        format!("{head}x = 1\n"),
        format!("{head}class R(TypedDict):\n    a: int\n    b: int\nq = SQL[R](\"--sql\\nSELECT a FROM t\")\n"),
        format!("{head}R = TypedDict(\"R\", {{\"a\": int}})\nq = SQL[R[int]](\"--sql\\nSELECT a FROM t\")\n"),
        format!("{head}q = SQL[dict[str, int]](\"--sql\\nSELEC\")\n"),
        format!("{head}class A(B):\n    a: int\nclass B(A, TypedDict):\n    b: int\nq = SQL[A](\"--sql\\nSELECT a FROM t\")\n"),
        format!("{head}q = SQL[Literal[1]](\"--sql\\nSELECT a FROM t\")\nr = SQL[list[int]](\"--sql\\nSELECT a FROM t\")\n"),
    ] {
        let expected: &[&str] = match text.contains("class R(TypedDict)") {
            true => &["6:column-count-mismatch R has 2 fields but query returns 1 columns"],
            false => &[],
        };
        assert_eq!(found(&text), expected, "{text}");
    }
}

#[test]
fn a_row_class_is_written_only_where_a_tuple_row_fits_and_a_name_is_free() {
    use sqlty_python::row_types::{add_row_types, RowStyle};
    let options = Options::new("postgres", None, None, false).unwrap();
    let import = "from sqlty.drivers.psycopg import execute\n";
    let pair = |query: &str, row: &str| {
        (format!("{import}Q = \"--sql\\n{query}\"\nexecute(c, Q)\n"), format!("from sqlty import SQL\n{import}Q = SQL[{row}](\"--sql\\n{query}\")\nexecute(c, Q)\n"))
    };
    let taken: String = (1..100)
        .map(|n| {
            format!(
                "QRow{} = 1\n",
                if n == 1 { String::new() } else { n.to_string() }
            )
        })
        .collect();
    let cases = [
        (
            "x = (".to_string(),
            pair("SELECT 1 AS n", "tuple[int]").1,
            RowStyle::NamedTuple,
        ),
        (
            pair("SELECT 1 AS n", "tuple[int, int]").0,
            pair("SELECT 1 AS n", "tuple[int, int]").1,
            RowStyle::NamedTuple,
        ),
        (
            pair("SELECT 1 AS n", "tuple[mod.Thing]").0,
            pair("SELECT 1 AS n", "tuple[mod.Thing]").1,
            RowStyle::Pydantic,
        ),
        (
            format!("{taken}{}", pair("SELECT 1 AS n", "tuple[int]").0),
            format!("{taken}{}", pair("SELECT 1 AS n", "tuple[int]").1),
            RowStyle::NamedTuple,
        ),
        (
            pair("SELECT 1 AS n", "list[int]").0,
            pair("SELECT 1 AS n", "list[int]").1,
            RowStyle::NamedTuple,
        ),
        (
            pair("SELECT 1 AS n", "\"QRow\"").0,
            pair("SELECT 1 AS n", "\"QRow\"").1,
            RowStyle::NamedTuple,
        ),
    ];
    for (before, after, style) in cases {
        let typed = add_row_types(&before, &after, &options, style, (3, 14));
        assert_eq!(typed, after, "{after}");
    }
    let (before, after) = pair("SELECT 1 AS n", "tuple[int]");
    assert!(
        add_row_types(&before, &after, &options, RowStyle::NamedTuple, (3, 14))
            .contains("Q = SQL[QRow](")
    );
}
