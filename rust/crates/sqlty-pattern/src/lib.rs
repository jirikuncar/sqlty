//! The macro behind `sqlty_sql::pattern!`.

mod expand;
#[cfg(test)]
mod tests;

/// A `sqlty_sql::Pattern` whose automaton for ASCII text is built with the crate: the pattern
/// as string literals, joined, then a `name = "..."` for each `{name}` in them.
///
/// ```text
/// static CALL: Pattern = pattern!(r"^{name}\." r"{name}\(", name = r"[a-z]\w*");
/// ```
#[proc_macro]
pub fn pattern(call: proc_macro::TokenStream) -> proc_macro::TokenStream {
    expand::expand(call.into()).into()
}
