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
    let other = "y = dict[str, int]()\n";
    assert!(add_row_types(
        &format!("{before}{other}"),
        &format!("{after}{other}"),
        &options,
        RowStyle::NamedTuple,
        (3, 14)
    )
    .contains("Q = SQL[QRow]("));
}

#[test]
fn a_type_alias_of_a_scalar_row_is_checked_and_one_with_arguments_is_not() {
    for alias in ["list[int]", "Literal[1, 2]", "str"] {
        let text = format!("from typing import Annotated, Final, Literal, Optional\nfrom sqlty import SQL\ntype R = {alias}\nq = SQL[R](\"--sql\\nSELECT a FROM t\")\n");
        let expected: &[&str] = match alias {
            "str" => &["4:column-type-mismatch R is expected but query column 'a' infers int"],
            _ => &[],
        };
        assert_eq!(found(&text), expected, "{alias}");
    }
}

#[test]
fn a_nested_typeddict_takes_keys_it_does_not_declare_only_with_extra_items() {
    for extra in [", extra_items=int", ", extra_items=ReadOnly[Never]", ""] {
        let text = format!("from typing import Never, ReadOnly, TypedDict\nfrom sqlty import SQL\nclass Inner(TypedDict{extra}):\n    a: int\nclass R(TypedDict):\n    j: Inner\nq = SQL[R](\"--sql\\nSELECT json_build_object('a', 1, 'b', 2) AS j\")\n");
        let expected: &[&str] = match extra {
            ", extra_items=int" => &[],
            _ => &["7:json-shape-mismatch R.j is Inner but query column 'j' builds JSON that does not fit: j has key 'b' that Inner does not declare"],
        };
        assert_eq!(found(&text), expected, "{extra}");
    }
}

#[test]
fn a_base_class_defined_below_its_subclass_adds_no_fields() {
    let text = "from typing import TypedDict\nfrom sqlty import SQL\nclass A(B, TypedDict):\n    a: int\nclass B(TypedDict):\n    b: int\nq = SQL[A](\"--sql\\nSELECT a FROM t\")\n";
    assert_eq!(found(text), [] as [&str; 0]);
}

#[test]
fn a_starred_argument_of_a_generic_row_leaves_its_field_unchecked() {
    let head =
        "from typing import TypedDict\nfrom sqlty import SQL\nclass G[T](TypedDict):\n    a: T\n";
    for row in ["G[*X]", "G[str]"] {
        let text = format!("{head}q = SQL[{row}](\"--sql\\nSELECT a FROM t\")\n");
        let expected: &[&str] = match row {
            "G[str]" => &["5:column-type-mismatch G[str].a is str but query column 'a' infers int"],
            _ => &[],
        };
        assert_eq!(found(&text), expected, "{row}");
    }
}

#[test]
fn a_literal_of_a_float_leaves_its_field_unchecked() {
    for lit in ["1.5", "-1.5"] {
        let text = format!("from typing import Literal, TypedDict\nfrom sqlty import SQL\nclass R(TypedDict):\n    a: Literal[{lit}]\nq = SQL[R](\"--sql\\nSELECT a FROM t\")\n");
        assert_eq!(found(&text), [] as [&str; 0], "{lit}");
    }
}

#[test]
fn a_redefined_base_that_names_its_subclass_is_read_once() {
    let text = "from typing import TypedDict\nfrom sqlty import SQL\nclass B(TypedDict):\n    b: int\nclass A(B):\n    a: int\nclass B(A):\n    c: int\nq = SQL[A](\"--sql\\nSELECT a FROM t\")\n";
    assert_eq!(
        found(text),
        ["9:column-count-mismatch A has 2 fields but query returns 1 columns"]
    );
}

#[test]
fn a_json_key_whose_annotation_is_not_read_takes_any_value() {
    let text = "from typing import TypedDict\nfrom sqlty import SQL\nclass Inner(TypedDict):\n    x: int\nclass Inner(Inner):\n    a: int\nclass R(TypedDict):\n    j: Inner\nq = SQL[R](\"--sql\\nSELECT json_build_object('a', 1, 'x', 'text') AS j\")\n";
    assert_eq!(found(text), [] as [&str; 0]);
}
