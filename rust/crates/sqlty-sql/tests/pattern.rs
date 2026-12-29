//! A [`Pattern`] matches as its regex does, whichever of its automata answers.

use std::borrow::Cow;

use regex::{Captures, Regex};
use sqlty_sql::{pattern, Aligned, Pattern, Words};

macro_rules! built {
    ($($shape:literal)*) => { [$((pattern!($shape), $shape)),*] };
}

fn shapes() -> [(Pattern, &'static str); 12] {
    built![
        r"\w+"
        r"[^\w]"
        r"[\w.]+"
        r"\s"
        r"[^\s;]"
        r"[\s\x1c-\x1f]"
        r"\d"
        r"\b"
        r"(?i)\bs\w*\b"
        r"\\w|\\\s"
        r"(?m)^\s*(\w)|.$"
        r"(?s).\b."
    ]
}

const TEXTS: [&str; 6] = ["", "a 3", "a-b", "é\u{a0}٣", "naïve name", "\u{2028}"];

type Spans = Vec<Vec<Option<(usize, usize)>>>;

fn spans<'t>(found: impl Iterator<Item = Captures<'t>>) -> Spans {
    found
        .map(|found| {
            (found
                .iter()
                .map(|group| group.map(|group| (group.start(), group.end()))))
            .collect()
        })
        .collect()
}

fn pairs() -> impl Iterator<Item = String> {
    (0..=127u8)
        .flat_map(|a| (0..=127u8).map(move |b| (char::from(a), char::from(b))))
        .map(|(a, b)| format!("{a}{b}\\w{a}"))
}

fn starts(text: &str) -> impl Iterator<Item = &str> {
    [1, 2, text.len()]
        .into_iter()
        .filter_map(|end| text.get(..end))
}

#[test]
fn an_ascii_regex_matches_as_a_unicode_one_in_ascii_text() {
    for (_, shape) in shapes() {
        let (pattern, unicode) = (Pattern::new(shape), Regex::new(shape).unwrap());
        for text in pairs() {
            assert_eq!(
                spans(pattern.captures_iter(&text)),
                spans(unicode.captures_iter(&text)),
                "{shape} {text:?}"
            );
        }
    }
}

#[test]
fn an_automaton_matches_as_the_regex() {
    let regexes = shapes().map(|(_, shape)| Regex::new(shape).unwrap());
    let texts: Vec<String> = pairs().collect();
    for texts in texts.chunks(128) {
        for ((pattern, shape), regex) in shapes().iter().zip(&regexes) {
            for text in texts.iter().flat_map(|text| starts(text)) {
                let found = pattern.is_match(text);
                assert_eq!(found, regex.is_match(text), "{shape} {text:?}");
            }
        }
    }
}

#[test]
fn every_search_agrees_with_the_regex() {
    for text in TEXTS {
        for (pattern, shape) in shapes() {
            let regex = Regex::new(shape).unwrap();
            assert_eq!(pattern.find(text), regex.find(text), "{shape} {text:?}");
            assert!(pattern.find_iter(text).eq(regex.find_iter(text)));
            assert_eq!(
                spans(pattern.captures(text).into_iter()),
                spans(regex.captures(text).into_iter())
            );
            assert_eq!(
                pattern.replace_all(text, "<$0>"),
                regex.replace_all(text, "<$0>")
            );
        }
    }
}

#[test]
fn text_without_a_match_is_left_borrowed() {
    static DIGITS: Pattern = pattern!(r"\d+");
    assert!(matches!(
        DIGITS.replace_all("none", ""),
        Cow::Borrowed("none")
    ));
    assert!(DIGITS.find("none").is_none() && DIGITS.captures("none").is_none());
}

#[test]
fn a_pattern_from_a_name_matches_it() {
    let name = Pattern::from(format!(r"\b{}\b", regex::escape("a.b")));
    assert!(name.is_match("é a.b") && !name.is_match("a_b"));
}

#[test]
fn a_long_text_is_searched_to_its_end() {
    static LAST: Pattern = pattern!(r"\bz\d\z");
    let text = "z ".repeat(40_000);
    for _ in 0..3 {
        assert!(!LAST.is_match(&text) && !LAST.is_match("z"));
        assert!(LAST.is_match(&format!("{text}z1")) && LAST.is_match("z1"));
    }
}

#[test]
fn an_automaton_that_does_not_load_leaves_the_search_to_the_regex() {
    static BROKEN: Aligned<4> = Aligned(*b"none");
    let pattern = Pattern::built(r"\w\d", &BROKEN.0);
    assert!(pattern.is_match("a1") && !pattern.is_match("a"));
}

#[test]
fn words_match_whole_and_as_written() {
    let words = Words::new(["run", "a.b"]);
    let found = |text: &str| words.regex().unwrap().is_match(text);
    assert!(found("db.run()") && found("a.b") && found("é run"));
    assert!(!found("rerun runs") && !found("a_b") && !found("érun"));
}

#[test]
fn too_many_names_do_not_compile() {
    let names: Vec<String> = (0..200_000)
        .map(|i| format!("name_{i}_of_a_helper"))
        .collect();
    let words = Words::new(names.iter().map(String::as_str));
    assert!(words.regex().is_none());
}
