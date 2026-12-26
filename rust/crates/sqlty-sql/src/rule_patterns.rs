use std::borrow::Cow;
use std::cell::LazyCell;
use std::fmt::{Display, Write as _};
use std::ops::Range;

use sqlty_rules::Rule;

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
pub(crate) enum Subject {
    Statement,
    Query,
    Column,
    Check,
    Grant,
    Function,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Condition {
    PrimaryKey,
    Identity,
    Scalar,
    AlwaysTrue,
    Existing,
    Referenced,
    Referencing,
}

pub(crate) struct Match {
    pub(crate) rule: Rule,
    pub(crate) message: String,
    pub(crate) fix: Option<&'static str>,
}

pub(crate) struct Candidate<'s> {
    pub(crate) subject: Subject,
    pub(crate) words: Vec<Cow<'s, str>>,
    pub(crate) conditions: Vec<Condition>,
    pub(crate) data_type: String,
}

impl<'s> Candidate<'s> {
    pub(crate) fn new(subject: Subject, words: Vec<Cow<'s, str>>) -> Candidate<'s> {
        Candidate {
            subject,
            words,
            conditions: Vec::new(),
            data_type: String::new(),
        }
    }

    pub(crate) fn when(mut self, condition: Condition, holds: bool) -> Candidate<'s> {
        self.conditions.extend(holds.then_some(condition));
        self
    }

    fn key(&self) -> String {
        let at = match self.subject {
            Subject::Column => 2,
            Subject::Function => 1,
            Subject::Statement | Subject::Query | Subject::Check | Subject::Grant => 0,
        };
        let key = self.words.get(at).map(|word| word.to_ascii_lowercase());
        key.unwrap_or_default()
    }
}

pub(crate) fn wanted(subject: Subject, key: &str) -> bool {
    !candidates(subject, key).is_empty()
}

type Words<'s> = [Cow<'s, str>];

type Values<'w> = Vec<(&'static str, Cow<'w, str>)>;

struct Hit {
    sequence: usize,
    at: Range<usize>,
}

pub(crate) fn matches(candidate: &Candidate) -> Vec<Match> {
    let hits = LazyCell::new(|| hits(&candidate.words));
    let mut found: Vec<Match> = Vec::new();
    let ids = candidates(candidate.subject, &candidate.key()).iter();
    for pattern in ids.filter_map(|&at| PATTERNS.get(at)) {
        if found.last().is_some_and(|last| last.rule == pattern.rule) {
            continue;
        }
        let Some(values) = pattern.values(candidate, &hits) else {
            continue;
        };
        let pieces = pattern
            .message
            .iter()
            .map(|piece| piece.render(&values, candidate));
        found.push(Match {
            rule: pattern.rule,
            message: Vec::from_iter(pieces).concat(),
            fix: pattern.fix,
        });
    }
    found
}

impl Pattern {
    fn values<'c>(
        &self,
        candidate: &'c Candidate,
        hits: &LazyCell<Vec<Hit>, impl FnOnce() -> Vec<Hit>>,
    ) -> Option<Values<'c>> {
        let holds = |condition| candidate.conditions.contains(condition);
        if !self.conditions.iter().all(holds) {
            return None;
        }
        let words = &*candidate.words;
        let (mut values, end) = bind(self.parts, words)?;
        let open = matches!(self.parts.last(), Some(Part::Rest));
        if !(open || matches!(words.get(end).map(|word| &**word), None | Some("("))) {
            return None;
        }
        if !(self.contains.is_empty() && self.lacks.is_empty()) {
            let within = |wanted: &'static [usize]| {
                let hits = hits.iter().filter(move |hit| hit.at.start >= end);
                hits.filter(move |hit| wanted.contains(&hit.sequence))
            };
            let found = within(self.contains).filter_map(|hit| words.get(hit.at.clone()));
            let found: Vec<Cow<str>> = found.map(written).collect();
            let missing = found.is_empty() && !self.contains.is_empty();
            if missing || within(self.lacks).next().is_some() {
                return None;
            }
            values.push(("found", found.join("`, `").into()));
        }
        Some(values)
    }
}

impl Piece {
    fn render<'c>(&self, values: &Values<'c>, candidate: &'c Candidate) -> Cow<'c, str> {
        let value = |wanted: &str| match wanted {
            "type" => candidate.data_type.as_str().into(),
            "statement" => written(&candidate.words),
            _ => {
                let bound = values.iter().find(|(name, _)| *name == wanted);
                bound.map(|(_, value)| value.clone()).unwrap_or_default()
            }
        };
        match self {
            Piece::Text(text) => (*text).into(),
            Piece::Value(name) => value(name),
            Piece::Capitals(name) => value(name).to_uppercase().into(),
        }
    }
}

fn hits(words: &Words) -> Vec<Hit> {
    let mut found = Vec::new();
    let mut lowercase = String::new();
    for (start, word) in words.iter().enumerate() {
        lowercase.clear();
        lowercase.push_str(word);
        lowercase.make_ascii_lowercase();
        found.extend(sequences(&lowercase).iter().filter_map(|&sequence| {
            let (_, width) = bind(SEQUENCES.get(sequence)?, words.get(start..)?)?;
            let at = start..start + width;
            Some(Hit { sequence, at })
        }));
    }
    found
}

fn bind<'w>(parts: &[Part], words: &'w Words) -> Option<(Values<'w>, usize)> {
    let mut values = Values::new();
    let mut at = 0;
    for (n, part) in parts.iter().enumerate() {
        let left = words.get(at..)?;
        let listed = |list: &'static [&'static str]| {
            let first = left.first()?;
            list.iter().find(|word| word.eq_ignore_ascii_case(first))
        };
        at += match part {
            Part::Word(word) => left.first()?.eq_ignore_ascii_case(word).then_some(1)?,
            Part::Any {
                name,
                among: [],
                except,
            } => {
                let width = width(left, parts.get(n + 1))?;
                if width == 1 && listed(except).is_some() {
                    return None;
                }
                values.push((name, written(left.get(..width)?)));
                width
            }
            Part::Any { name, among, .. } => {
                values.push((name, (*listed(among)?).into()));
                1
            }
            Part::Rest => 0,
        };
    }
    Some((values, at))
}

fn width(words: &Words, next: Option<&Part>) -> Option<usize> {
    if let Some(Part::Word(end)) = next {
        let mut after = words.iter().skip(1);
        return Some(after.position(|word| word.eq_ignore_ascii_case(end))? + 1);
    }
    let dots = words.iter().skip(1).step_by(2);
    let width = 1 + 2 * dots.take_while(|word| *word == ".").count();
    (!words.is_empty()).then_some(width.min(words.len()))
}

fn written<'w>(words: &'w Words) -> Cow<'w, str> {
    if let [word] = words {
        return Cow::Borrowed(word);
    }
    let mut text = String::new();
    for word in words {
        if !(text.is_empty() || text.ends_with('.') || matches!(&**word, "." | ",")) {
            text.push(' ');
        }
        text.push_str(word);
    }
    text.into()
}

pub(crate) fn listed(items: &[impl Display], separator: &str) -> String {
    let mut text = String::new();
    for item in items {
        if !text.is_empty() {
            text.push_str(separator);
        }
        let _ = write!(text, "{item}");
    }
    text
}
