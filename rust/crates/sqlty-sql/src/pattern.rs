use std::borrow::Cow;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::sync::OnceLock;

use regex::{Captures, Match, Regex, Replacer};
use regex_automata::dfa::{dense::DFA, Automaton};
use regex_automata::Input;

const AUTOMATON_BYTES: usize = 1 << 15;

/// The bytes of an automaton, aligned as it reads them; [`pattern!`](crate::pattern) writes it.
#[doc(hidden)]
#[derive(Debug)]
#[repr(C, align(4))]
pub struct Aligned<const N: usize>(pub [u8; N]);

/// A regex. One written with [`pattern!`](crate::pattern) has an automaton built with the
/// crate, which tells whether ASCII text matches; what matched, and any more than the first
/// 32 KiB, takes a regex compiled when first needed, once for ASCII text and once for any
/// other: without the Unicode tables of `\w`, `\s`, `\d` and `\b` it compiles many times
/// faster, and on ASCII text both match the same.
///
/// ```
/// static NAME: sqlty_sql::Pattern = sqlty_sql::pattern!(r"\b\w+\b");
///
/// for text in ["a name", "a naïveté"] {
///     let last = NAME.find_iter(text).last();
///     assert_eq!(last.map(|word| word.as_str()), text.strip_prefix("a "));
/// }
/// ```
#[derive(Debug)]
pub struct Pattern {
    source: Cow<'static, str>,
    built: Option<&'static [u8]>,
    automaton: OnceLock<Option<DFA<&'static [u32]>>>,
    searched: AtomicUsize,
    ascii: OnceLock<Regex>,
    unicode: OnceLock<Regex>,
}

impl Pattern {
    /// The pattern `source`, which must be valid.
    pub const fn new(source: &'static str) -> Self {
        Self::of(Cow::Borrowed(source), None)
    }

    /// The pattern `source` with its automaton.
    #[doc(hidden)]
    pub const fn built(source: &'static str, automaton: &'static [u8]) -> Self {
        Self::of(Cow::Borrowed(source), Some(automaton))
    }

    const fn of(source: Cow<'static, str>, built: Option<&'static [u8]>) -> Self {
        Self {
            source,
            built,
            automaton: OnceLock::new(),
            searched: AtomicUsize::new(0),
            ascii: OnceLock::new(),
            unicode: OnceLock::new(),
        }
    }

    /// Whether `text` has a match.
    pub fn is_match(&self, text: &str) -> bool {
        self.scan(text)
            .unwrap_or_else(|| self.regex(text).is_match(text))
    }

    /// The first match in `text`.
    pub fn find<'t>(&self, text: &'t str) -> Option<Match<'t>> {
        self.matching(text)?.find(text)
    }

    /// The matches in `text`.
    pub fn find_iter<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Match<'a>> {
        self.matching(text)
            .into_iter()
            .flat_map(move |regex| regex.find_iter(text))
    }

    /// The groups of the first match in `text`.
    pub fn captures<'t>(&self, text: &'t str) -> Option<Captures<'t>> {
        self.matching(text)?.captures(text)
    }

    /// The groups of each match in `text`.
    pub fn captures_iter<'a>(&'a self, text: &'a str) -> impl Iterator<Item = Captures<'a>> {
        self.matching(text)
            .into_iter()
            .flat_map(move |regex| regex.captures_iter(text))
    }

    /// `text` with each match replaced.
    pub fn replace_all<'t>(&self, text: &'t str, by: impl Replacer) -> Cow<'t, str> {
        match self.matching(text) {
            Some(regex) => regex.replace_all(text, by),
            None => Cow::Borrowed(text),
        }
    }

    fn matching(&self, text: &str) -> Option<&Regex> {
        (self.scan(text) != Some(false)).then(|| self.regex(text))
    }

    fn scan(&self, text: &str) -> Option<bool> {
        let built = self.built?;
        let searched = self.searched.load(Relaxed).saturating_add(text.len());
        if searched > AUTOMATON_BYTES || self.ascii.get().is_some() || !text.is_ascii() {
            return None;
        }
        self.searched.fetch_add(text.len(), Relaxed);
        let load = || Some(DFA::from_bytes(built).ok()?.0);
        let automaton = self.automaton.get_or_init(load).as_ref()?;
        let found = automaton.try_search_fwd(&Input::new(text).earliest(true));
        Some(found.ok()?.is_some())
    }

    fn regex(&self, text: &str) -> &Regex {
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
        Self::of(Cow::Owned(source), None)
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
