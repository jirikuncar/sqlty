use crate::common::*;
use sqlty_python::rows::json_shape::*;
use sqlty_python::types::info::{Annotation, Dict};
use sqlty_python::types::resolve::TypingAliases;
use sqlty_sql::json::{JsonField, JsonShape, JsonValue};

fn problems(shape: &JsonShape, annotation: &str) -> Vec<String> {
    let parsed = sqlty_python::parse::expression(annotation).unwrap();
    let annotation = Annotation {
        expr: *parsed.into_syntax().body,
        source: Arc::from(annotation),
    };
    let ctx = Context {
        defs: &Dict::new(),
        aliases: &TypingAliases::default(),
        lax: false,
        validated: false,
    };
    json_problems(shape, &annotation, &ctx, "")
}

#[test]
fn the_problems_of_an_unnamed_value_start_at_its_members() {
    let int = JsonValue::new(JsonShape::Integer, false);
    let object = JsonShape::Object(vec![JsonField {
        name: "a".into(),
        value: int.clone(),
        optional: false,
    }]);
    assert_eq!(
        problems(&JsonShape::Array(Box::new(int)), "str"),
        ["is str but the query builds an array"]
    );
    assert_eq!(
        problems(&object, "dict[str, str]"),
        ["a is str but the query builds an integer"]
    );
}

fn value(shape: JsonShape, nullable: bool) -> JsonValue {
    JsonValue::new(shape, nullable)
}

fn nested(depth: usize, around: &str) -> (JsonShape, String) {
    let mut shape = JsonShape::Integer;
    let mut annotation = "str".to_string();
    for _ in 0..depth {
        shape = JsonShape::Array(Box::new(value(shape, false)));
        annotation = format!("{around}[{annotation}]");
    }
    (shape, annotation)
}

#[test]
fn each_annotation_form_is_checked_against_the_json_the_query_builds() {
    let object = |name: &str, shape| {
        JsonShape::Object(vec![JsonField {
            name: name.into(),
            value: value(shape, false),
            optional: false,
        }])
    };
    let nulls = JsonShape::Array(Box::new(value(JsonShape::Integer, true)));
    let map = JsonShape::Map(Box::new(value(JsonShape::Integer, false)));
    let (deep, deep_list) = nested(40, "list");
    let optional = (0..40).fold("int".to_string(), |inner, _| format!("Optional[{inner}]"));
    let cases: Vec<(JsonShape, String, &str)> = vec![
        (JsonShape::String, "1".into(), ""),
        (JsonShape::String, "'int'".into(), "is int but the query builds a string"),
        (JsonShape::String, "'int['".into(), ""),
        (JsonShape::String, "Optional[int]".into(), "is int but the query builds a string"),
        (JsonShape::String, "Union[int, bytes]".into(), "is int but the query builds a string"),
        (JsonShape::String, "Annotated[int, 1]".into(), "is int but the query builds a string"),
        (JsonShape::String, optional, ""),
        (nulls.clone(), "list[Literal[None]]".into(), ""),
        (nulls, "list[Literal[1]]".into(), "[] can be null but is declared Literal[1]"),
        (JsonShape::Boolean, "str".into(), "is str but the query builds a boolean"),
        (JsonShape::Integer, "None".into(), "is None but the query builds an integer"),
        (deep, deep_list, ""),
        (JsonShape::Array(Box::new(value(JsonShape::Integer, false))), "list".into(), ""),
        (JsonShape::Array(Box::new(value(JsonShape::Integer, false))), "Foo".into(), ""),
        (map.clone(), "dict".into(), ""),
        (map.clone(), "Foo".into(), ""),
        (map, "list[int]".into(), "is list[int] but the query builds a map"),
        (object("a", JsonShape::Integer), "dict".into(), ""),
        (object("a", JsonShape::Integer), "list[int]".into(), "is list[int] but the query builds an object"),
        (object("a", JsonShape::Integer), "dict[str]".into(), ""),
        (object("a", JsonShape::Integer), "dict[()]".into(), ""),
        (object("a", JsonShape::Integer), "dict[int, str]".into(), "has keys of int but JSON object keys are strings | a is str but the query builds an integer"),
    ];
    for (shape, annotation, expected) in &cases {
        assert_eq!(
            problems(shape, annotation).join(" | "),
            *expected,
            "{annotation}"
        );
    }
}

#[test]
fn a_summary_counts_the_problems_past_the_first_three() {
    let found: Vec<String> = ["a", "b", "c", "d", "e"].map(String::from).to_vec();
    assert_eq!(summarize(&found), "a; b; c; and 2 more");
}
