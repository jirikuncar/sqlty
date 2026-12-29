use crate::common::*;
use sqlty_python::calls::*;

#[test]
fn a_module_without_markers_has_no_helpers() {
    let source = Source::new("from typing import Annotated\nx = 1\n", (3, 14)).unwrap();
    assert!(index_functions(&source).is_empty());
}

fn helper_index() -> Arc<sqlty_python::index::HelperIndex> {
    use sqlty_python::index::{helpers_of, Builder, Module};
    let helpers = "from typing import Annotated\nimport sqlty\ndef run(query: Annotated[str, sqlty.SQL]):\n    pass\ndef fetch[T](query: Annotated[str, sqlty.SQL], row: type[T]) -> list[T]:\n    pass\nclass Db:\n    @classmethod\n    def go(cls, query: Annotated[str, sqlty.SQL]):\n        pass\n";
    let helpers = Source::new(helpers, (3, 14)).unwrap().named(Some("h"));
    let found = helpers_of(&helpers);
    let mut builder = Builder::new((3, 14));
    builder.add_found("h", Arc::new(Module::parsed(Arc::new(helpers))), &found);
    builder.build()
}

fn sites_of(text: &str, variants: Option<usize>) -> Vec<String> {
    let index = helper_index();
    let source = Source::new(text, (3, 14)).unwrap().named(Some("u"));
    sqlty_python::check::sites(&source, Some(&index), Some("u"), variants)
        .into_iter()
        .map(|site| {
            format!(
                "{:?} {:?} {:?}",
                site.typed,
                site.unchecked.map(Rule::name),
                site.queries
            )
        })
        .collect()
}

#[test]
fn helper_calls_read_their_queries_through_the_index() {
    let cases: [(&str, Option<usize>, &[&str]); 5] = [
        ("from typing import Annotated\nimport sqlty\nclass Repo:\n    def run(self, query: Annotated[str, sqlty.SQL]):\n        pass\n    @property\n    def go(self):\n        self.run(\"SELECT 1\")\n    @staticmethod\n    def s(self):\n        self.run(\"SELECT 2\")\n", None, &["None None [\"SELECT 1\"]"]),
        ("from typing import Annotated, Any\nfrom h import fetch\ndef f(q):\n    fetch(q, \"Any\")\n    fetch(q, \"(\")\n    fetch(q, Annotated[Any, 1])\n    fetch(q, Annotated[Any])\n", None, &["Some((4, 4)) Some(\"dynamic-query\") []", "Some((5, 5)) Some(\"dynamic-query\") []", "Some((6, 6)) Some(\"dynamic-query\") []", "Some((7, 7)) Some(\"dynamic-query\") []"]),
        ("from h import run\n", None, &[]),
        ("import h\nfrom h import run\ndef f(flag, *args):\n    run(*args)\n    h.run(\"SELECT 1\")\n    h.Db.go(\"SELECT 2\")\n    q = \"SELECT 3\" if flag else \"SELECT 4\"\n    run(q)\n", Some(8), &["None None [\"SELECT 1\"]", "None None [\"SELECT 2\"]", "None None [\"SELECT 3\", \"SELECT 4\"]"]),
        ("from h import run\ndef f():\n    q = \"SELECT 1\"\n    run(q)\n", None, &["None Some(\"dynamic-query\") []"]),
    ];
    for (text, variants, expected) in cases {
        assert_eq!(sites_of(text, variants), expected, "{text}");
    }
}

#[test]
fn a_helper_query_the_module_also_writes_in_an_f_string_is_left_to_its_marker() {
    let call = "from h import run\nrun(\"--sql\\nSELECT \" + \"1\")\n";
    assert_eq!(
        sites_of(call, Some(8)),
        ["None None [\"--sql\\nSELECT 1\"]"]
    );
    let written = format!("{call}y = \"\" f\"--sql\\nSELECT 1{{a:{{w}}}}\"\n");
    assert_eq!(sites_of(&written, Some(8)), ["None None []"]);
}

const OPTED_OUT: &str = "import sqlite3\nfrom typing import Annotated, Any\nfrom h import fetch\nclass Repo:\n    def m(self, conn: sqlite3.Connection, q):\n        conn.execute(q)\n        conn.execute(*q)\n        User.objects.raw(*q)\n        conn.execute('SELECT 1' if q else 'SELECT 2')\n        fetch('SELECT 3', int)\ndef f(q):\n    fetch(q, \"Any\")\n    fetch(q, \"(\")\n    fetch(q, Annotated[Any, 1])\n    fetch(q, Annotated[Any])\n";

#[test]
fn query_calls_add_driver_calls_to_helper_calls() {
    let index = helper_index();
    let source = Source::new(OPTED_OUT, (3, 14)).unwrap().named(Some("u"));
    let sites: Vec<String> =
        sqlty_python::check::query_calls(&source, Some(&index), Some("u"), Some(8))
            .into_iter()
            .map(|site| format!("{:?} {:?}", site.unchecked.map(Rule::name), site.queries))
            .collect();
    assert_eq!(
        sites,
        [
            "None [\"SELECT 3\"]",
            "Some(\"dynamic-query\") []",
            "Some(\"dynamic-query\") []",
            "Some(\"dynamic-query\") []",
            "Some(\"dynamic-query\") []",
            "Some(\"dynamic-query\") []",
            "None [\"SELECT 1\", \"SELECT 2\"]",
        ]
    );
}

#[test]
fn a_helper_call_with_an_any_row_is_not_reported() {
    use sqlty_python::check::{module, Run};
    use sqlty_python::rows::Settings;
    let index = helper_index();
    let options = Options::new("postgres", None, None, false).unwrap();
    let rules = RuleConfig::from_overrides(Some(
        [("dynamic-query".to_string(), "warn".to_string())].into(),
    ))
    .unwrap();
    let coerce = HashSet::new();
    let settings = Settings {
        options: &options,
        rules: &rules,
        index: None,
        module: Some("u"),
        coerce: &coerce,
    };
    let run = Run {
        settings: &settings,
        has_schema: false,
        lint: &|_| Vec::new(),
        helpers: Some(&index),
        variants: Some(8),
    };
    let source = Arc::new(Source::new(OPTED_OUT, (3, 14)).unwrap().named(Some("u")));
    let lines: Vec<usize> = module(OPTED_OUT, Some(&source), &run)
        .diagnostics
        .iter()
        .filter(|reported| reported.diagnostic.rule == Rule::DynamicQuery)
        .map(|reported| reported.diagnostic.line)
        .collect();
    assert_eq!(lines, [6, 13, 15]);
}

#[test]
fn a_query_is_marked_by_its_first_comment() {
    let marker =
        regex::Regex::new(r"^[\s\x1c-\x1f]*--[\s\x1c-\x1f]?sql(?:[\s\x1c-\x1f]|$)").unwrap();
    let pieces = ["", "\n", "\x1c", "\u{a0}", "-", "--", "sql", "é"];
    let mut marked = 0;
    for at in 0..pieces.len().pow(5) {
        let query: String = (0..5)
            .map(|place| pieces[at / pieces.len().pow(place) % pieces.len()])
            .collect();
        assert_eq!(is_marked(&query), marker.is_match(&query), "{query:?}");
        marked += usize::from(is_marked(&query));
    }
    assert!(marked > 100, "{marked}");
}
