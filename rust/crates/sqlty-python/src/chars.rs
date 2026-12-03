use std::sync::LazyLock;

use regex::Regex;

pub(crate) fn is_word(c: char) -> bool {
    opens_word(c.encode_utf8(&mut [0; 4]))
}

pub(crate) fn opens_word(text: &str) -> bool {
    static WORD: LazyLock<Regex> = LazyLock::new(|| sqlty_sql::regex(r"^[\p{L}\p{N}_]"));
    WORD.is_match(text)
}
