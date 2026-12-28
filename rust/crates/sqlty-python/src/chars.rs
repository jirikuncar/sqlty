use sqlty_sql::Pattern;

pub(crate) fn is_word(c: char) -> bool {
    opens_word(c.encode_utf8(&mut [0; 4]))
}

pub(crate) fn opens_word(text: &str) -> bool {
    static WORD: Pattern = Pattern::new(r"^[\p{L}\p{N}_]");
    match text.chars().next() {
        Some(c) if c.is_ascii() => c.is_ascii_alphanumeric() || c == '_',
        _ => WORD.on(text).is_match(text),
    }
}
