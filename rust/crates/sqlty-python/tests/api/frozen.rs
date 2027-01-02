use ruff_python_ast::name::Name;
use sqlty_python::frozen::Table;

#[test]
fn a_later_pair_wins() {
    let table: Table = [("b", "1"), ("a", "2"), ("b", "3")]
        .into_iter()
        .map(|(k, v)| (k.into(), v.into()))
        .collect();
    assert_eq!(table.keys().collect::<Vec<_>>(), ["a", "b"]);
    assert_eq!(table.get("b").map(Name::as_str), Some("3"));
    assert_eq!(table.get("c"), None);
}
