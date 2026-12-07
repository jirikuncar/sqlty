use crate::common::*;
use sqlty_python::params::*;

#[test]
fn an_annotated_target_names_its_class() {
    let options = Options::new("postgres", None, None, false).unwrap();
    let source =
        "from sqlty import SQL\nq: SQL = SQL[tuple[int]](\"--sql\\nSELECT 1 WHERE %(a)s\")\n";
    assert!(add_param_types(source, &options, false).contains("SQL[tuple[int], QParams]"));
}

#[test]
fn imports_go_above_the_classes_with_bare_carriage_returns() {
    let options = Options::new("postgres", None, None, false).unwrap();
    let source = "import os\r\rx = 1\rfrom sqlty import SQL\rq = SQL[tuple[int]](\"--sql\\nSELECT 1 WHERE now() > %(a)s AND %(b)s::uuid IS NULL\")\r";
    let typed = add_param_types(source, &options, false);
    let class = typed.find("class ").unwrap();
    assert!(typed.find("import uuid").unwrap() < class, "{typed:?}");
    assert!(
        typed.starts_with("import datetime\r\nimport os\r\rx = 1\r"),
        "{typed:?}"
    );
}

fn typed(source: &str) -> String {
    let options = Options::new("postgres", None, None, false).unwrap();
    add_param_types(source, &options, false)
}

const QUERY: &str = "SQL[tuple[int]](\"--sql\\nSELECT 1 WHERE %(a)s\")";

#[test]
fn a_target_with_every_class_name_taken_gets_untyped_params() {
    let taken: String = (1..100)
        .map(|n| match n {
            1 => "QParams = 1\n".to_string(),
            n => format!("QParams{n} = 1\n"),
        })
        .collect();
    let source = format!("from sqlty import SQL\n{taken}q = {QUERY}\n");
    assert!(typed(&source).contains("q = SQL[tuple[int], typing.Any]("));
    let one_free = source.replace("QParams42 = 1\n", "");
    assert!(typed(&one_free).contains("q = SQL[tuple[int], QParams42]("));
}

#[test]
fn a_target_that_spells_no_class_name_gets_a_json_prefix() {
    let typed = typed(&format!(
        "from sqlty import SQL\n_1 = {QUERY}\n__ = {QUERY}\n"
    ));
    assert!(
        typed.contains("class Json1Params(typing.TypedDict):"),
        "{typed}"
    );
    assert!(
        typed.contains("class JsonParams(typing.TypedDict):"),
        "{typed}"
    );
    let named = self::typed(&format!("from sqlty import SQL\nq = {QUERY}\n"));
    assert!(!named.contains("class Json"), "{named}");
}

#[test]
fn a_new_class_follows_the_generated_ones() {
    let once = typed(&format!("from sqlty import SQL\nq = {QUERY}\n"));
    let twice = typed(&format!(
        "{once}r = {}\n",
        QUERY.replace("%(a)s", "%(b)s::text = ''")
    ));
    let q = twice.find("class QParams").unwrap();
    let r = twice.find("class RParams").unwrap();
    assert!(q < r && r < twice.find("q = SQL").unwrap(), "{twice}");
}

#[test]
fn classes_go_on_a_new_line_after_an_import_that_ends_the_file() {
    let typed = typed(&format!("from sqlty import SQL; q = {QUERY}"));
    assert!(
        typed.contains("from sqlty import SQL; q = SQL[tuple[int], QParams](\"--sql\\nSELECT 1 WHERE %(a)s\")\n\n\n# sqlty: generated\n"),
        "{typed}"
    );
}

#[test]
fn an_unfinished_from_import_names_nothing() {
    let typed = typed(&format!("from sqlty import SQL\nfrom x\nq = {QUERY}\n"));
    assert!(typed.contains("q = SQL[tuple[int], QParams]("), "{typed}");
}

#[test]
fn classes_keep_the_line_endings_of_the_file() {
    let typed = typed(&format!("from sqlty import SQL\r\nq = {QUERY}\r\n"));
    assert!(
        typed.contains("# sqlty: generated\r\nclass QParams(typing.TypedDict):\r\n"),
        "{typed}"
    );
}
