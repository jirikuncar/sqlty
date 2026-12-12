use crate::common::*;
use sqlty_python::calls::*;

#[test]
fn a_module_without_markers_has_no_helpers() {
    let source = Source::new("from typing import Annotated\nx = 1\n", (3, 14)).unwrap();
    assert!(index_functions(&source).is_empty());
}

fn sites_of(text: &str, variants: Option<usize>) -> Vec<String> {
    use sqlty_python::index::{helpers_of, Builder, Module};
    let helpers = "from typing import Annotated\nimport sqlty\ndef run(query: Annotated[str, sqlty.SQL]):\n    pass\ndef fetch[T](query: Annotated[str, sqlty.SQL], row: type[T]) -> list[T]:\n    pass\nclass Db:\n    @classmethod\n    def go(cls, query: Annotated[str, sqlty.SQL]):\n        pass\n";
    let helpers = Source::new(helpers, (3, 14)).unwrap().named(Some("h"));
    let found = helpers_of(&helpers);
    let mut builder = Builder::new((3, 14));
    builder.add_found("h", Arc::new(Module::parsed(Arc::new(helpers))), &found);
    let index = builder.build();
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
