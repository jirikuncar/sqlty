//! What `pattern!` writes, and what it refuses.

#[path = "../src/expand.rs"]
mod expand;

fn expanded(call: &str) -> String {
    call.parse().map_or_else(
        |error: proc_macro2::LexError| error.to_string(),
        |call| expand::expand(call).to_string(),
    )
}

#[test]
fn literals_are_joined_and_parts_filled_in() {
    let whole = expanded(r#"r"^--sql\s(\w+)\s(\w+){2}$""#);
    let parts = expanded(r#"r"^--sql" r"\s({name})\s({name}){2}$", name = r"\w+","#);
    assert!(whole.contains(r#"Pattern :: built ("^--sql\\s(\\w+)\\s(\\w+){2}$""#));
    assert_eq!(whole, parts);
}

#[test]
fn a_pattern_without_an_automaton_does_not_build() {
    for (call, error) in [
        (r#"r"(a""#, "unclosed group"),
        (r#"r"\p{L}""#, "Unicode not allowed here"),
        (r#"r"a", b"#, "expected `=`"),
        ("a", "expected string literal"),
    ] {
        let found = expanded(call);
        assert!(
            found.contains("compile_error") && found.contains(error),
            "{call}: {found}"
        );
    }
}
