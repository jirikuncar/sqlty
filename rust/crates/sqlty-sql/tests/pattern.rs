//! The ASCII and the Unicode regex of a [`Pattern`] match the same.

use regex::Regex;
use sqlty_sql::{Pattern, Words};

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
