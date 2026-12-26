use proptest::prelude::*;
use sqlty_python::checker::Diagnostic;
use sqlty_python::rules::{Rule, RuleConfig, Severity};
use sqlty_python::suppress::{add_ignores, apply_sql, sql_ignores};
use sqlty_sql::highlight::{highlight, Highlight};

use crate::draw::{check, Draw};

type Ignore = Option<(Option<&'static [&'static str]>, bool)>;

#[rustfmt::skip]
const LINES: [(&str, Ignore); 25] = [
    ("", None),
    ("  \t", None),
    ("-- note", None),
    ("-- sqlty: ignored", None),
    ("-- sqlty: ignore", Some((None, true))),
    ("-- sqlty: ignore[select-star]", Some((Some(&["select-star"]), true))),
    ("\t--sqlty:ignore[unknown-column, select-star ]", Some((Some(&["unknown-column", "select-star"]), true))),
    ("-- sqlty: ignore[nope]", Some((Some(&["nope"]), true))),
    ("SELECT * FROM t;", None),
    ("SELECT 1; -- sqlty: ignore[select-star]", Some((Some(&["select-star"]), false))),
    ("SELECT '-- sqlty: ignore';", Some((None, false))),
    ("$$", None),
    ("SELECT 'é😀'; -- sqlty: ignore", Some((None, false))),
    ("\u{a0}-- sqlty: ignore", Some((None, false))),
    ("/* -- sqlty: ignore[unknown-column] */", Some((Some(&["unknown-column"]), false))),
    ("-- name: q", None),
    ("-- sqlty: ignore[select-star] -- sqlty: ignore", Some((Some(&["select-star"]), true))),
    ("  -- sqlty: ignore[]", Some((Some(&[]), true))),
    ("-- sqlty: ignore[select-star", Some((None, true))),
    ("\x0b-- sqlty: ignore", Some((None, false))),
    ("SELECT 1 AS \"-- sqlty: ignore\";", Some((None, false))),
    ("SELECT id", None),
    ("FROM t;", None),
    ("/* why */", None),
    ("/* a */ SELECT 1", None),
];
const ENDINGS: [&str; 3] = ["\n", "\r\n", "\r"];
const RULES: [Rule; 2] = [Rule::SelectStar, Rule::UnknownColumn];

#[derive(Debug)]
struct Case {
    lines: Vec<(usize, &'static str)>,
    diagnostics: Vec<(usize, Rule)>,
}

fn case(d: &mut Draw<'_>) -> Case {
    let count = d.int(0, 12);
    let mut lines: Vec<(usize, &'static str)> = Vec::new();
    for at in 0..count {
        let line = d.int(0, LINES.len() - 1);
        let ending = d.pick(&ENDINGS);
        lines.push((
            line,
            if at + 1 == count && d.bool() {
                ""
            } else {
                ending
            },
        ));
    }
    let diagnostics = d.list(0, 6, |d| (d.int(1, count + 1), d.pick(&RULES)));
    Case { lines, diagnostics }
}

#[derive(PartialEq)]
enum Class {
    Blank,
    Comment,
    Other,
}

fn class(text: &str) -> Class {
    let text = text.trim_matches(|c: char| c.is_ascii_whitespace());
    let block = text.len() >= 4
        && text.starts_with("/*")
        && text.ends_with("*/")
        && !text[2..text.len() - 2].contains("*/");
    if text.is_empty() {
        Class::Blank
    } else if text.starts_with("--") || block {
        Class::Comment
    } else {
        Class::Other
    }
}

fn joined(lines: &[(usize, &str)]) -> Vec<Vec<usize>> {
    let mut found: Vec<Vec<usize>> = Vec::new();
    let mut after_cr = false;
    for &(index, ending) in lines {
        match found.last_mut() {
            Some(line) if after_cr && LINES[index].0.is_empty() && ending.starts_with('\n') => {
                line.push(index)
            }
            _ => found.push(vec![index]),
        }
        after_cr = ending == "\r";
    }
    found
}

type Model = Vec<(usize, usize, usize, Option<&'static [&'static str]>)>;

fn model(lines: &[(usize, &str)], text: &str, statements: &[std::ops::Range<usize>]) -> Model {
    let bytes = text.as_bytes();
    let line_of = |at: usize| {
        (0..at)
            .filter(|&j| {
                bytes[j] == b'\n' || (bytes[j] == b'\r' && bytes.get(j + 1) != Some(&b'\n'))
            })
            .count()
            + 1
    };
    let lines = joined(lines);
    let text = |line: &Vec<usize>| -> String {
        let parts: Vec<_> = line.iter().map(|&index| LINES[index].0).collect();
        parts.concat()
    };
    let mut found = Vec::new();
    for (at, parts) in lines.iter().enumerate() {
        let Some((part, (rules, alone))) = parts
            .iter()
            .enumerate()
            .find_map(|(part, &index)| Some((part, LINES[index].1?)))
        else {
            continue;
        };
        let before = parts[..part].iter().map(|&index| LINES[index].0);
        let alone = alone && before.collect::<String>().trim_ascii().is_empty();
        let line = at + 1;
        let (mut covers, mut through) = (line, line);
        if alone {
            for (below, parts) in lines.iter().enumerate().skip(at + 1) {
                match class(&text(parts)) {
                    Class::Blank => break,
                    Class::Comment => {}
                    Class::Other => {
                        covers = below + 1;
                        through = statements
                            .iter()
                            .filter(|statement| line_of(statement.start) == covers)
                            .map(|statement| line_of(statement.end.max(statement.start + 1) - 1))
                            .fold(covers, usize::max);
                        break;
                    }
                }
            }
        }
        found.push((line, covers, through, rules));
    }
    found
}

fn diagnostic(rule: Rule, line: usize, message: String) -> Diagnostic {
    Diagnostic {
        rule,
        message,
        severity: Severity::Error,
        line,
        span: 0..0,
        fix: Vec::new(),
        related: Vec::new(),
    }
}

#[test]
fn sql_ignores_cover_the_line_the_model_says() {
    let rules = RuleConfig::from_overrides(Some(
        [("unused-ignore".to_string(), "error".to_string())].into(),
    ))
    .expect("known rules");
    check(case, |case| {
        let text: String = case
            .lines
            .iter()
            .flat_map(|&(index, ending)| [LINES[index].0, ending])
            .collect();
        let statements = sqlty_sql::analyzer::statement_ranges(&text, "postgres");
        let expected = model(&case.lines, &text, &statements);
        let found = sql_ignores(&text, &statements);
        let lines: Vec<_> = found
            .iter()
            .map(|ignore| (ignore.line, ignore.covers, ignore.through))
            .collect();
        let want: Vec<_> = expected
            .iter()
            .map(|&(line, covers, through, _)| (line, covers, through))
            .collect();
        prop_assert_eq!(&lines, &want, "{:?}", text);
        prop_assert!(found
            .iter()
            .all(|ignore| ignore.line <= ignore.covers && ignore.covers <= ignore.through));

        let mut used = std::collections::HashSet::new();
        let mut want = Vec::new();
        let mut diagnostics = Vec::new();
        for (k, &(line, rule)) in case.diagnostics.iter().enumerate() {
            let message = format!("d{k}");
            diagnostics.push(diagnostic(rule, line, message.clone()));
            let by = expected.iter().find_map(|&(at, covers, through, names)| {
                let named = match names {
                    None => true,
                    Some(names) => names.contains(&rule.name()),
                };
                let covered = (covers..=through).contains(&line);
                (covered && named).then_some((at, names.map(|_| rule.name())))
            });
            match by {
                Some(key) => {
                    used.insert(key);
                }
                None => want.push((rule.name(), line, message)),
            }
        }
        let comment_lines: Vec<usize> = expected.iter().map(|&(line, ..)| line).collect();
        for &(line, _, _, names) in &expected {
            let unused: Vec<Option<&str>> = match names {
                None => vec![None],
                Some(names) => names.iter().map(|name| Some(*name)).collect(),
            };
            for name in unused {
                if !used.contains(&(line, name)) {
                    let written = name.map_or("-- sqlty: ignore".to_string(), |name| {
                        format!("-- sqlty: ignore[{name}]")
                    });
                    let message = format!("'{written}' suppresses no diagnostic");
                    want.push(("unused-ignore", line, message));
                }
            }
        }
        let kept = apply_sql(&found, diagnostics, &rules);
        for unused in kept.iter().filter(|kept| kept.rule == Rule::UnusedIgnore) {
            prop_assert!(comment_lines.contains(&unused.line), "{unused:?}");
        }
        let mut kept: Vec<_> = kept
            .into_iter()
            .map(|kept| (kept.rule.name(), kept.line, kept.message))
            .collect();
        kept.sort();
        want.sort();
        prop_assert_eq!(kept, want, "{:?}", text);
        Ok(())
    });
}

fn code(text: &str) -> String {
    let mut found = text.to_string();
    for (range, kind) in highlight(text, "postgres", None).into_iter().rev() {
        if kind == Highlight::Comment {
            found.replace_range(range, "");
        }
    }
    found.split_whitespace().collect()
}

#[test]
fn an_added_ignore_silences_its_rule_and_leaves_the_sql() {
    check(case, |case| {
        let text: String = (case.lines.iter())
            .flat_map(|&(index, ending)| [LINES[index].0, ending])
            .collect();
        if text.matches("$$").count() % 2 == 1 {
            return Ok(());
        }
        let mut rules = std::collections::BTreeMap::<_, std::collections::BTreeSet<_>>::new();
        let lines = joined(&case.lines);
        for &(line, rule) in &case.diagnostics {
            let parts = lines.get(line - 1).into_iter().flatten();
            let written: String = parts.map(|&index| LINES[index].0).collect();
            if class(&written) == Class::Other {
                rules.entry(line).or_default().insert(rule.name());
            }
        }
        let (added, skipped) = add_ignores(&text, &rules, true);
        prop_assert_eq!(code(&added), code(&text), "{:?}", text);
        rules.retain(|line, _| !skipped.contains(line));
        prop_assert_eq!(&add_ignores(&added, &rules, true).0, &added, "{:?}", text);
        let statements = sqlty_sql::analyzer::statement_ranges(&added, "postgres");
        let found = sql_ignores(&added, &statements);
        for (line, names) in &rules {
            for name in names {
                let silenced = found.iter().any(|ignore| {
                    let named = ignore.rules.as_ref();
                    (ignore.covers..=ignore.through).contains(line)
                        && named.is_none_or(|rules| rules.iter().any(|rule| rule == name))
                });
                prop_assert!(silenced, "{name} on line {line} of {added:?}");
            }
        }
        Ok(())
    });
}
