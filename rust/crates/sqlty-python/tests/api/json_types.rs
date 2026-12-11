use crate::common::*;
use sqlty_python::json_types::{add_json_types, JsonTypes};
use sqlty_sql::analyzer;

const Q: &str = "from sqlty import SQL\n";

fn typed(name: &str, module: &str) -> String {
    let (schema, _) =
        analyzer::load_schema_with_skipped("CREATE TABLE t (id INT NOT NULL, j JSONB)", "postgres");
    let options = Options::new("postgres", Some(&schema), None, false).unwrap();
    add_json_types(module, &options, JsonTypes::parse(name).unwrap(), (3, 14))
}

#[test]
fn json_types_names_each_choice() {
    let parsed: Vec<_> = JsonTypes::NAMES
        .iter()
        .map(|name| JsonTypes::parse(name))
        .collect();
    assert_eq!(
        parsed,
        [
            Some(JsonTypes::Any),
            Some(JsonTypes::TypedDict),
            Some(JsonTypes::Json)
        ]
    );
    assert_eq!(JsonTypes::parse("dict"), None);
}

#[test]
fn json_columns_are_typed_where_the_query_says_how() {
    let row = |sql: &str| format!("{Q}q = SQL[tuple[typing.Any]](\"{sql}\")\n");
    let object = "SELECT jsonb_build_object('a', 1.5, 'b', true, 'c', null) AS doc";
    let cases: Vec<(&str, String, &str)> = vec![
        ("typing.TypedDict", row("SELECT jsonb_build_object('a', 'null'::jsonb) AS doc"), "from sqlty import SQL\n\n\n# sqlty: generated\nclass Doc(typing.TypedDict):\n    a: None\n\n\nq = SQL[tuple[Doc]](\"SELECT jsonb_build_object('a', 'null'::jsonb) AS doc\")\n"),
        ("typing.TypedDict", "x = (".into(), "x = ("),
        ("typing.TypedDict", format!("{Q}f(1)\nX[int](\"SELECT 1\")\nSQL[int](\"SELECT 1\")\nSQL[list[typing.Any]](\"SELECT 1\")\nSQL[tuple[int]](\"SELECT 1\")\n"), "from sqlty import SQL\nf(1)\nX[int](\"SELECT 1\")\nSQL[int](\"SELECT 1\")\nSQL[list[typing.Any]](\"SELECT 1\")\nSQL[tuple[int]](\"SELECT 1\")\n"),
        ("typing.TypedDict", row("SELEC"), "from sqlty import SQL\nq = SQL[tuple[typing.Any]](\"SELEC\")\n"),
        ("typing.TypedDict", row("SELECT 1, 2"), "from sqlty import SQL\nq = SQL[tuple[typing.Any]](\"SELECT 1, 2\")\n"),
        ("typing.TypedDict", row(object), "from sqlty import SQL\n\n\n# sqlty: generated\nclass Doc(typing.TypedDict):\n    a: float\n    b: bool\n    c: typing.Any | None\n\n\nq = SQL[tuple[Doc]](\"SELECT jsonb_build_object('a', 1.5, 'b', true, 'c', null) AS doc\")\n"),
        ("typing.TypedDict", format!("{Q}del x\ndef f(): pass\n{}", row(object).trim_start_matches(Q)), "from sqlty import SQL\n\n\n# sqlty: generated\nclass Doc(typing.TypedDict):\n    a: float\n    b: bool\n    c: typing.Any | None\n\n\ndel x\ndef f(): pass\nq = SQL[tuple[Doc]](\"SELECT jsonb_build_object('a', 1.5, 'b', true, 'c', null) AS doc\")\n"),
        ("typing.TypedDict", row(object).replace('\n', "\r\n"), "from sqlty import SQL\r\n\r\n\r\n# sqlty: generated\r\nclass Doc(typing.TypedDict):\r\n    a: float\r\n    b: bool\r\n    c: typing.Any | None\r\n\r\n\r\nq = SQL[tuple[Doc]](\"SELECT jsonb_build_object('a', 1.5, 'b', true, 'c', null) AS doc\")\r\n"),
        ("typing.TypedDict", format!("q = SQL[tuple[typing.Any]](\"{object}\")\nfrom sqlty import SQL"), "q = SQL[tuple[Doc]](\"SELECT jsonb_build_object('a', 1.5, 'b', true, 'c', null) AS doc\")\nfrom sqlty import SQL\n\n\n# sqlty: generated\nclass Doc(typing.TypedDict):\n    a: float\n    b: bool\n    c: typing.Any | None\n\n\n"),
        ("typing.TypedDict", row(r#"SELECT jsonb_build_object('a', 1) AS \"1a\""#), "from sqlty import SQL\n\n\n# sqlty: generated\nclass Json1a(typing.TypedDict):\n    a: int\n\n\nq = SQL[tuple[Json1a]](\"SELECT jsonb_build_object('a', 1) AS \\\"1a\\\"\")\n"),
        ("sqlty.JSON", format!("{Q}q = SQL[tuple[Any]](\"SELECT j FROM t\")\n"), "import sqlty\nfrom sqlty import SQL\nq = SQL[tuple[sqlty.JSON]](\"SELECT j FROM t\")\n"),
    ];
    for (name, module, expected) in &cases {
        assert_eq!(typed(name, module), *expected, "{module}");
    }
}

#[test]
fn a_column_whose_class_names_are_all_taken_stays_any() {
    let taken: String = (1..100)
        .map(|n| {
            format!(
                "J{} = 1\n",
                if n == 1 { String::new() } else { n.to_string() }
            )
        })
        .collect();
    let module = format!(
        "{Q}{taken}q = SQL[tuple[typing.Any]](\"SELECT jsonb_build_object('a', 1) AS j\")\n"
    );
    assert_eq!(typed("typing.TypedDict", &module), module);
}
