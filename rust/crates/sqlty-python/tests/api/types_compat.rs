use crate::common::*;
use sqlty_python::types::compat::*;
use sqlty_python::types::resolve::{unwrap_qualifiers, TypingAliases};
use sqlty_python::types::ty::{builtins, Promotions, Ty};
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

#[test]
fn a_row_type_takes_a_column_by_its_field_and_a_literal_set_by_value() {
    let text = "from typing import TypedDict\nclass Row(TypedDict):\n    a: int\n";
    let source = Arc::new(Source::new(text, (3, 14)).unwrap());
    let found = extract_type_definitions(&source, None, None);
    let row = found.get("Row").unwrap();
    assert!(check_type_compatibility(row, "b", None));
    assert!(!check_type_compatibility(row, "b", Some("int")));
    assert!(accepts(None, None, Promotions::Numeric));
    assert_eq!(set_member(&Lit::Bool(true)), Lit::Int("1".into()));
    let one = Lit::Int("1".into());
    let values = Ty::literal([Lit::Bool(true), one.clone()]);
    assert_eq!(
        declared_literal_values(&values, std::slice::from_ref(&one)),
        Some(vec![Lit::Bool(true)])
    );
    let list = Ty::Generic(
        Arc::clone(builtins().column("list").unwrap()),
        vec![Ty::any()],
    );
    assert_eq!(declared_literal_values(&list, &[one]), None);
}

#[test]
fn a_protocol_is_a_row_kind_of_its_own() {
    let text = "from typing import Protocol\nclass Row(Protocol):\n    a: int\n";
    let source = Arc::new(Source::new(text, (3, 14)).unwrap());
    let found = extract_type_definitions(&source, None, None);
    assert_eq!(
        found.get("Row").map(|row| row.kind.as_str()),
        Some("Protocol")
    );
}

#[test]
fn an_int_field_takes_only_the_numbers_a_driver_loads() {
    let int = Ty::Class(Arc::clone(builtins().column("int").unwrap()));
    let drivers = sqlty_drivers::valued(sqlty_drivers::Language::Python);
    for (sql, host) in drivers.flat_map(sqlty_drivers::Driver::reads) {
        assert_eq!(
            accepts(Some(&int), Some(host), Promotions::Numeric),
            matches!(host, "int" | "typing.Any"),
            "{sql} is {host}"
        );
    }
}
