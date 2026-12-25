mod subjects;

use std::cell::LazyCell;
use std::ops::Range;

use sqlparser::ast::Statement;

use super::{Finding, Raw, Rule};
use subjects::{subjects, Candidate};

include!(concat!(env!("OUT_DIR"), "/rule_patterns.rs"));

struct Pattern {
    rule: Rule,
    parts: &'static [Part],
    conditions: &'static [Condition],
    contains: &'static [usize],
    lacks: &'static [usize],
    message: &'static [Piece],
    fix: Option<&'static str>,
}

enum Part {
    Word(&'static str),
    Any {
        name: &'static str,
        among: &'static [&'static str],
        except: &'static [&'static str],
    },
    Rest,
}

enum Piece {
    Text(&'static str),
    Value(&'static str),
    Capitals(&'static str),
}

#[derive(Clone, Copy)]
enum Subject {
    Statement,
    Column,
    Check,
    Grant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Condition {
    PrimaryKey,
    Identity,
    Scalar,
    AlwaysTrue,
}

type Values = Vec<(&'static str, String)>;

struct Hit {
    sequence: usize,
    at: usize,
    text: String,
}

type Hits<'a> = LazyCell<Vec<Hit>, &'a dyn Fn() -> Vec<Hit>>;

pub(super) fn judge(
    stmt: &Raw,
    parsed: Option<&Statement>,
    sql: &str,
    span: &Range<usize>,
    tokens: &[String],
) -> Vec<Finding> {
    let mut found = Vec::new();
    for candidate in subjects(stmt, parsed, sql, tokens) {
        let search = || hits(&candidate.words);
        let hits = Hits::new(&search);
        let mut reported = None;
        let key = candidate.key().unwrap_or_default();
        let patterns = candidates(candidate.subject, key).iter();
        for pattern in patterns.filter_map(|&at| PATTERNS.get(at)) {
            if reported == Some(pattern.rule) {
                continue;
            }
            let Some(values) = pattern.values(&candidate, &hits) else {
                continue;
            };
            reported = Some(pattern.rule);
            found.push(Finding {
                rule: pattern.rule,
                message: Vec::from_iter(pattern.message.iter().map(|p| p.render(&values))).concat(),
                span: span.clone(),
                fix: pattern
                    .fix
                    .zip(candidate.definition.as_deref())
                    .and_then(|(ty, definition)| retyped(&candidate, definition, ty))
                    .unwrap_or_default(),
            });
        }
    }
    found
}

impl Pattern {
    fn values(&self, candidate: &Candidate, hits: &Hits) -> Option<Values> {
        let (mut values, end) = bind(self.parts, &candidate.words)?;
        let open = matches!(self.parts.last(), Some(Part::Rest));
        let next = candidate.words.get(end).map(String::as_str);
        if !(open || matches!(next, None | Some("("))) {
            return None;
        }
        let holds = |condition| candidate.conditions.contains(condition);
        if !self.conditions.iter().all(holds) {
            return None;
        }
        if !(self.contains.is_empty() && self.lacks.is_empty()) {
            let within = |wanted: &'static [usize]| {
                let hits = hits.iter().filter(move |hit| hit.at >= end);
                hits.filter(move |hit| wanted.contains(&hit.sequence))
            };
            let found: Vec<&str> = within(self.contains).map(|hit| hit.text.as_str()).collect();
            let missing = found.is_empty() && !self.contains.is_empty();
            if missing || within(self.lacks).next().is_some() {
                return None;
            }
            values.push(("found", found.join("`, `")));
        }
        values.push(("type", candidate.type_text()));
        Some(values)
    }
}

impl Piece {
    fn render(&self, values: &Values) -> String {
        let value = |wanted: &str| {
            let bound = values.iter().rev().find(|(name, _)| *name == wanted);
            bound.map(|(_, value)| value.clone()).unwrap_or_default()
        };
        match self {
            Piece::Text(text) => (*text).to_string(),
            Piece::Value(name) => value(name),
            Piece::Capitals(name) => value(name).to_uppercase(),
        }
    }
}

fn hits(words: &[String]) -> Vec<Hit> {
    let starting = words
        .iter()
        .enumerate()
        .flat_map(|(at, word)| sequences(word).iter().map(move |&sequence| (sequence, at)));
    starting
        .filter_map(|(sequence, at)| {
            let left = words.get(at..)?;
            let (_, width) = bind(SEQUENCES.get(sequence)?, left)?;
            let text = left.get(..width)?.join(" ");
            Some(Hit { sequence, at, text })
        })
        .collect()
}

fn bind(parts: &[Part], words: &[String]) -> Option<(Values, usize)> {
    let mut values = Values::new();
    let mut at = 0;
    for (n, part) in parts.iter().enumerate() {
        let left = words.get(at..)?;
        at += match part {
            Part::Word(word) => (left.first()? == word).then_some(1)?,
            Part::Any {
                name,
                among,
                except,
            } => {
                let (value, width) = capture(left, parts.get(n + 1))?;
                let admitted = among.is_empty() || among.contains(&value.as_str());
                if !admitted || except.contains(&value.as_str()) {
                    return None;
                }
                values.push((name, value));
                width
            }
            Part::Rest => 0,
        };
    }
    Some((values, at))
}

fn capture(words: &[String], next: Option<&Part>) -> Option<(String, usize)> {
    if let Some(Part::Word(end)) = next {
        let width = words.iter().skip(1).position(|word| word == end)? + 1;
        return Some((words.get(..width)?.join(" "), width));
    }
    let dots = words
        .iter()
        .skip(1)
        .step_by(2)
        .take_while(|word| *word == ".")
        .count();
    let width = (1 + 2 * dots).min(words.len());
    (width > 0).then_some((words.get(..width)?.concat(), width))
}

fn retyped(
    candidate: &Candidate,
    definition: &[(usize, &str)],
    ty: &str,
) -> Option<Vec<(Range<usize>, String)>> {
    let types = candidate.words.iter().skip(2);
    let base: Vec<&String> = types.take_while(|word| *word != "(").collect();
    let end = |at: usize| definition.get(at).map(|(start, text)| start + text.len());
    let modified = definition.get(1).is_some_and(|(_, text)| *text == "(");
    let closing = definition.iter().position(|(_, text)| *text == ")");
    let kept = closing.filter(|_| modified).unwrap_or(0);
    let &(at, written) = definition
        .first()
        .filter(|(_, text)| base.first().is_some_and(|w| w.eq_ignore_ascii_case(text)))?;
    let ty = match written.bytes().any(|byte| byte.is_ascii_lowercase()) {
        true => ty.to_lowercase(),
        false => ty.to_string(),
    };
    let dropped = end(kept)?..end(kept + base.len() - 1)?;
    let mut fix = vec![(at..at + written.len(), ty)];
    fix.extend((!dropped.is_empty()).then(|| (dropped, String::new())));
    Some(fix)
}
