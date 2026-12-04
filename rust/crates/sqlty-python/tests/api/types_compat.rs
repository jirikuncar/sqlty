use crate::common::*;
use sqlty_python::types::compat::*;
use sqlty_python::types::resolve::{unwrap_qualifiers, TypingAliases};
use sqlty_python::types::{extract::extract_type_definitions, symbols::Source};

#[test]
fn rarer_fields_and_args() {
    let text = "from typing import TypedDict\nclass Row(TypedDict):\n    a: int\n";
    let source = Arc::new(Source::new(text, (3, 14)).unwrap());
    let found = extract_type_definitions(&source, None, None);
    assert!(field_type(found.get("Row").unwrap(), "b").is_none());
}

#[test]
fn typing_set_aliases_resolve_to_builtins() {
    let text = "import typing\nfrom typing import TypedDict\nclass Row(TypedDict):\n    a: typing.Set[int]\n    b: typing.FrozenSet[int]\n";
    let source = Arc::new(Source::new(text, (3, 14)).unwrap());
    let found = extract_type_definitions(&source, None, None);
    let row = found.get("Row").unwrap();
    assert_eq!(field_type(row, "a").unwrap().display(), "set[int]");
    assert_eq!(field_type(row, "b").unwrap().display(), "frozenset[int]");
}

#[test]
fn a_subscript_of_a_subscript_is_not_a_qualifier() {
    let parsed = sqlty_python::parse::expression("a[0][int]").unwrap();
    let annotation = &parsed.syntax().body;
    let (unwrapped, required) = unwrap_qualifiers(annotation, &TypingAliases::default());
    assert!(std::ptr::eq(unwrapped, annotation.as_ref()));
    assert_eq!(required, None);
}
