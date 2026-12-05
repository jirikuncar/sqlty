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
