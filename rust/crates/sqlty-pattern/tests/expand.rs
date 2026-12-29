//! What `pattern!` writes, and what it refuses.

use proc_macro2::TokenStream;
use quote::quote;

#[path = "../src/expand.rs"]
mod expand;

fn expanded(call: TokenStream) -> String {
    expand::expand(call).to_string()
}

#[test]
fn literals_are_joined_and_parts_filled_in() {
    let whole = expanded(quote!(r"^--sql\s(\w+)\s(\w+){2}$"));
    let parts = expanded(quote!(r"^--sql" r"\s({name})\s({name}){2}$", name = r"\w+",));
    assert!(whole.contains(r#"Pattern :: built ("^--sql\\s(\\w+)\\s(\\w+){2}$""#));
    assert_eq!(whole, parts);
}

#[test]
fn a_pattern_without_an_automaton_does_not_build() {
    for (call, error) in [
        (quote!(r"(a"), "unclosed group"),
        (quote!(r"\p{L}"), "Unicode not allowed here"),
        (quote!(r"a", b), "expected `=`"),
        (quote!(r"a{gpa}", gap = "b"), "no {gap} in the pattern"),
        (quote!(a), "expected string literal"),
    ] {
        let found = expanded(call);
        assert!(found.contains("compile_error") && found.contains(error));
    }
}
