use std::borrow::Cow;
use std::sync::OnceLock;

use regex::Regex;

/// A regex compiled when first used, once for ASCII text and once for any other: without the
/// Unicode tables of `\w`, `\s`, `\d` and `\b` it compiles many times faster, and on ASCII
/// text both match the same.
///
/// ```
/// static NAME: sqlty_sql::Pattern = sqlty_sql::Pattern::new(r"\b\w+\b");
///
/// for text in ["a name", "a naïveté"] {
///     let last = NAME.on(text).find_iter(text).last();
///     assert_eq!(last.map(|word| word.as_str()), text.strip_prefix("a "));
/// }
/// ```
#[derive(Debug)]
pub struct Pattern {
    source: Cow<'static, str>,
    ascii: OnceLock<Option<Regex>>,
    unicode: OnceLock<Option<Regex>>,
}

impl Pattern {
    /// The pattern `source`, which must be valid.
    pub const fn new(source: &'static str) -> Self {
        Self::of(Cow::Borrowed(source))
    }

    const fn of(source: Cow<'static, str>) -> Self {
        Self {
            source,
            ascii: OnceLock::new(),
            unicode: OnceLock::new(),
        }
    }

    /// Any of `names` as a whole word.
    pub fn words<'n>(names: impl IntoIterator<Item = &'n str>) -> Self {
        let names: Vec<String> = names.into_iter().map(regex::escape).collect();
        Self::from(format!(r"\b(?:{})\b", names.join("|")))
    }

    /// The regex to search `text` with; it may miss matches in any other text.
    #[expect(clippy::expect_used, reason = "patterns are written in the source")]
    pub fn on(&self, text: &str) -> &Regex {
        self.fitting(text).expect("a valid pattern")
    }

    /// [`Pattern::on`], `None` for more names than a regex holds.
    pub fn fitting(&self, text: &str) -> Option<&Regex> {
        match text.is_ascii() {
            true => (self.ascii).get_or_init(|| Regex::new(&ascii(&self.source)).ok()),
            false => (self.unicode).get_or_init(|| Regex::new(&self.source).ok()),
        }
        .as_ref()
    }
}

impl From<String> for Pattern {
    fn from(source: String) -> Self {
        Self::of(Cow::Owned(source))
    }
}

fn ascii(source: &str) -> String {
    let mut found = String::with_capacity(source.len());
    let mut chars = source.chars();
    while let Some(c) = chars.next() {
        let escaped = if c == '\\' { chars.next() } else { None };
        match escaped {
            Some('w') => found.push_str("[0-9A-Za-z_]"),
            Some('s') => found.push_str(r"[\t-\r ]"),
            Some('d') => found.push_str("[0-9]"),
            Some('b') => found.push_str(r"(?-u:\b)"),
            escaped => found.extend([c].into_iter().chain(escaped)),
        }
    }
    found
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;

    const SHAPES: [&str; 12] = [
        r"\w+",
        r"[^\w]",
        r"[\w.]+",
        r"\s",
        r"[^\s;]",
        r"[\s\x1c-\x1f]",
        r"\d",
        r"\b",
        r"(?i)\bs\w*\b",
        r"\\w|\\\s",
        r"(?m)^\s*(\w)|.$",
        r"(?s).\b.",
    ];

    fn spans(regex: &Regex, text: &str) -> Vec<Vec<Option<(usize, usize)>>> {
        regex
            .captures_iter(text)
            .map(|found| {
                (found
                    .iter()
                    .map(|group| group.map(|group| (group.start(), group.end()))))
                .collect()
            })
            .collect()
    }

    #[test]
    fn both_regexes_match_the_same_in_ascii_text() {
        for shape in SHAPES {
            let pattern = Pattern::new(shape);
            let unicode = Regex::new(shape).unwrap();
            for (first, second) in (0..=127u8).flat_map(|a| (0..=127u8).map(move |b| (a, b))) {
                let text = format!("{0}{1}\\w{0}", char::from(first), char::from(second));
                assert_eq!(
                    spans(pattern.on(&text), &text),
                    spans(&unicode, &text),
                    "{shape} {text:?}"
                );
            }
        }
    }

    #[test]
    fn other_text_is_matched_with_unicode_tables() {
        let pattern = Pattern::new(r"\b\w+\b\s\d");
        assert!(pattern.on("é\u{a0}٣").is_match("é\u{a0}٣"));
        assert!(!pattern.on("a 3").is_match("é\u{a0}٣"));
    }

    #[test]
    fn words_match_whole_and_as_written() {
        let words = Pattern::words(["run", "a.b"]);
        let found = |text: &str| words.on(text).is_match(text);
        assert!(found("db.run()") && found("a.b") && found("é run"));
        assert!(!found("rerun runs") && !found("a_b") && !found("érun"));
    }

    #[test]
    fn too_many_names_do_not_compile() {
        let names: Vec<String> = (0..200_000)
            .map(|i| format!("name_{i}_of_a_helper"))
            .collect();
        let words = Pattern::words(names.iter().map(String::as_str));
        assert!(words.fitting("").is_none());
    }
}
