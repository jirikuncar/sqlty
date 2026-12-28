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
    ascii: OnceLock<Regex>,
    unicode: OnceLock<Regex>,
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

    /// The regex to search `text` with; it may miss matches in any other text.
    pub fn on(&self, text: &str) -> &Regex {
        match text.is_ascii() {
            true => self.ascii.get_or_init(|| compiled(&ascii(&self.source))),
            false => self.unicode.get_or_init(|| compiled(&self.source)),
        }
    }
}

#[expect(clippy::expect_used, reason = "patterns are written in the source")]
fn compiled(source: &str) -> Regex {
    Regex::new(source).expect("a valid pattern")
}

impl From<String> for Pattern {
    fn from(source: String) -> Self {
        Self::of(Cow::Owned(source))
    }
}

/// Any of some names as a whole word, compiled when first used, once for any text: only a
/// [`Pattern`] with Unicode tables is worth compiling twice.
#[derive(Debug)]
pub struct Words {
    source: String,
    regex: OnceLock<Option<Regex>>,
}

impl Words {
    /// Any of `names`.
    pub fn new<'n>(names: impl IntoIterator<Item = &'n str>) -> Self {
        let names: Vec<String> = names.into_iter().map(regex::escape).collect();
        Self {
            source: format!(r"\b(?:{})\b", names.join("|")),
            regex: OnceLock::new(),
        }
    }

    /// The regex; `None` for more names than one holds.
    pub fn regex(&self) -> Option<&Regex> {
        (self.regex.get_or_init(|| Regex::new(&self.source).ok())).as_ref()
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
