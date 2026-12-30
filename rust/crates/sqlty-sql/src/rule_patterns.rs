use std::borrow::Cow;
use std::cell::Cell;
use std::fmt::{self, Display, Write as _};
use std::hash::BuildHasher as _;

use rustc_hash::FxBuildHasher;
use sqlty_rules::Rule;

include!(concat!(env!("OUT_DIR"), "/rule_patterns.rs"));
include!("../patterns/slot.rs");

pub(crate) type Conditions = u32;

struct Pattern {
    rule: Rule,
    parts: &'static [Part],
    reads: usize,
    needs: Conditions,
    contains: &'static [&'static [Part]],
    message: &'static [Piece],
    fix: Option<&'static str>,
}

#[derive(PartialEq)]
enum Part {
    Word(&'static str),
    Any {
        among: &'static [&'static str],
        except: &'static [&'static str],
    },
    Rest,
}

enum Piece {
    Text(&'static str),
    Value(Value),
    Capitals(Value),
    Given(Given),
}

#[derive(Clone, Copy)]
enum Value {
    Part(usize, &'static [&'static str]),
    Found,
    Statement,
}

pub(crate) struct State {
    last: bool,
    wakes: u32,
    live: &'static [usize],
    accepts: &'static [usize],
    next: [u16; CLASSES],
}

const VALUE: usize = 64;
const QUOTED: usize = 200;

impl State {
    pub(crate) fn after(&'static self, class: usize) -> &'static State {
        let next = self.next.get(class);
        next.and_then(|&at| STATES.get(usize::from(at)))
            .unwrap_or(self)
    }

    pub(crate) fn wakes(&self, word: &str) -> bool {
        let initial = word.bytes().next().unwrap_or_default();
        self.wakes >> (initial % 32) & 1 == 1
    }

    pub(crate) fn may_match(&self, have: Conditions) -> bool {
        met(self.live, have).next().is_some()
    }

    pub(crate) fn last(&self) -> bool {
        self.last
    }

    pub(crate) fn matched(&self, have: Conditions) -> bool {
        met(self.accepts, have).next().is_some()
    }

    pub(crate) fn needs(&self) -> Conditions {
        let needs = met(self.accepts, Conditions::MAX).map(|pattern| pattern.needs);
        needs.fold(0, |all, needs| all | needs)
    }

    pub(crate) fn reads(&self, have: Conditions) -> usize {
        let reads = met(self.accepts, have).map(|pattern| pattern.reads);
        reads.max().unwrap_or(0)
    }

    pub(crate) fn matches<'c>(
        &'static self,
        candidate: &'c Candidate,
    ) -> impl Iterator<Item = Match> + 'c {
        let mut last = None;
        met(self.accepts, candidate.have).filter_map(move |pattern| {
            if last == Some(pattern.rule) {
                return None;
            }
            let searched = pattern.admits(&candidate.words)?;
            let mut message = String::with_capacity(pattern.message.iter().map(Piece::size).sum());
            for piece in pattern.message {
                piece.render(pattern, candidate, &searched, &mut message);
            }
            message.shrink_to_fit();
            last = Some(pattern.rule);
            Some(Match {
                rule: pattern.rule,
                message,
                fix: pattern.fix,
                nested: pattern.needs & NESTED != 0,
                cut: 0,
            })
        })
    }
}

#[derive(Clone)]
pub(crate) struct Match {
    pub(crate) rule: Rule,
    pub(crate) message: String,
    pub(crate) fix: Option<&'static str>,
    pub(crate) nested: bool,
    pub(crate) cut: u64,
}

pub(crate) struct Candidate<'s> {
    pub(crate) words: Vec<Cow<'s, str>>,
    pub(crate) have: Conditions,
    pub(crate) given: &'s dyn Fn(Given, &mut String),
}

impl<'s> Candidate<'s> {
    pub(crate) fn new(words: Vec<Cow<'s, str>>, have: Conditions) -> Candidate<'s> {
        Candidate {
            words,
            have,
            given: &|_, _| (),
        }
    }
}

pub(crate) fn given(condition: Conditions, holds: bool) -> Conditions {
    condition * Conditions::from(holds)
}

pub(crate) fn scan_statement<'w>(words: impl IntoIterator<Item = &'w str>) -> &'static State {
    let [statement, ..] = &STATES;
    scan(statement, words)
}

pub(crate) fn scan_subject<'w>(words: impl IntoIterator<Item = &'w str>) -> &'static State {
    let [_, subject, ..] = &STATES;
    scan(subject, words)
}

pub(crate) fn follow(classes: impl IntoIterator<Item = usize>) -> &'static State {
    let [_, subject, ..] = &STATES;
    classes.into_iter().fold(subject, State::after)
}

pub(crate) type Known = (&'static str, usize);

pub(crate) const fn known(word: &'static str) -> Known {
    (word, class(word))
}

macro_rules! shape {
    ($($word:literal)*) => { [$($crate::rule_patterns::known($word)),*] };
}
pub(crate) use shape;

pub(crate) fn judged<const N: usize>(
    shape: &[Known],
    have: Conditions,
    named: impl FnOnce() -> [String; N],
    given: &dyn Fn(Given, &mut String),
) -> Option<Match> {
    let state = follow(shape.iter().map(|(_, class)| *class));
    if !state.matched(have) {
        return None;
    }
    let mut named = named().into_iter();
    let words = shape.iter().map(|(word, _)| match *word {
        "" => named.next().unwrap_or_default().into(),
        word => word.into(),
    });
    let words: Vec<Cow<str>> = words.collect();
    let cut = Cell::new(0);
    let shorten = |text: &str| {
        if text.len() > QUOTED {
            cut.set(FxBuildHasher.hash_one((cut.get(), text)));
        }
    };
    words.iter().for_each(|word| shorten(word));
    let candidate = Candidate {
        words,
        have,
        given: &|value, text| {
            let start = text.len();
            given(value, text);
            shorten(text.get(start..).unwrap_or_default());
        },
    };
    let found = state.matches(&candidate).next();
    found.map(|found| Match {
        cut: cut.get(),
        ..found
    })
}

pub(crate) fn scan<'w>(
    mut state: &'static State,
    words: impl IntoIterator<Item = &'w str>,
) -> &'static State {
    for word in words {
        if state.last {
            break;
        }
        if state.wakes(word) {
            state = state.after(class(word));
        }
    }
    state
}

pub(crate) const fn class(word: &str) -> usize {
    if word.len() > LONGEST {
        return 0;
    }
    let at = slot(word.as_bytes(), SEED, WORDS.len());
    match WORDS.split_at_checked(at) {
        Some((_, [(known, class), ..])) if known.eq_ignore_ascii_case(word) => *class,
        _ => 0,
    }
}

#[derive(Default)]
pub(crate) struct Word {
    bytes: [u8; LONGEST],
    length: usize,
}

impl Word {
    pub(crate) fn is_empty(&self) -> bool {
        self.length == 0
    }

    pub(crate) fn of(item: &impl Display) -> Word {
        let mut word = Word::default();
        let _ = write!(word, "{item}");
        word
    }

    pub(crate) fn push(&mut self, byte: u8) {
        if let Some(free) = self.bytes.get_mut(self.length) {
            *free = byte;
        }
        self.length += 1;
    }

    pub(crate) fn class(&self) -> usize {
        let word = self.bytes.get(..self.length);
        word.map_or(0, |word| {
            class(std::str::from_utf8(word).unwrap_or_default())
        })
    }
}

impl fmt::Write for Word {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        text.bytes().for_each(|byte| self.push(byte));
        let fits = self.length <= LONGEST;
        fits.then_some(()).ok_or(fmt::Error)
    }
}

pub(crate) fn glob(name: &str) -> &'static str {
    let within = |part: &str| {
        let mut spans = name.as_bytes().windows(part.len());
        spans.any(|span| span.eq_ignore_ascii_case(part.as_bytes()))
    };
    let mut globs = GLOBS.iter().filter(|(_, part)| within(part));
    globs.next().map_or("", |(glob, _)| glob)
}

fn met(ids: &'static [usize], have: Conditions) -> impl Iterator<Item = &'static Pattern> {
    let patterns = ids.iter().filter_map(|&at| PATTERNS.get(at));
    patterns.filter(move |pattern| pattern.needs & !have == 0)
}

type Words<'s> = [Cow<'s, str>];

impl Pattern {
    fn admits(&self, words: &Words) -> Option<String> {
        if self.reads < usize::MAX {
            return Some(String::new());
        }
        let end = end(self.parts, words)?;
        if self.contains.is_empty() {
            return Some(String::new());
        }
        let starts = (end..words.len()).filter_map(|start| words.get(start..));
        let found = starts.filter_map(|words| {
            let mut ends = self
                .contains
                .iter()
                .filter_map(|parts| self::end(parts, words));
            words.get(..ends.next()?).map(written)
        });
        let found: Vec<Cow<str>> = found.collect();
        (!found.is_empty()).then(|| found.join("`, `"))
    }

    fn part<'w>(
        &self,
        at: usize,
        listed: &'static [&'static str],
        words: &'w Words,
    ) -> Cow<'w, str> {
        let span = spans(self.parts, words).nth(at);
        let span = span.map_or(&[][..], |(_, span)| span);
        let known = span.first().and_then(|word| listed_as(listed, word));
        known.map_or_else(|| written(span), Cow::Borrowed)
    }
}

impl Part {
    fn width(&self, words: &Words) -> usize {
        match self {
            Part::Any { among: [], .. } => {
                let dots = words.iter().skip(1).step_by(2);
                let width = 1 + 2 * dots.take_while(|word| *word == ".").count();
                width.min(words.len())
            }
            Part::Word(_) | Part::Any { .. } => words.len().min(1),
            Part::Rest => 0,
        }
    }

    fn admits(&self, span: &Words) -> bool {
        let first = span.first().map_or("", |word| word);
        match self {
            Part::Word(expected) => expected.eq_ignore_ascii_case(first),
            Part::Any { except, .. } => span.len() > 1 || listed_as(except, first).is_none(),
            Part::Rest => true,
        }
    }
}

fn spans<'w>(
    parts: &'static [Part],
    words: &'w Words,
) -> impl Iterator<Item = (&'static Part, &'w Words<'w>)> {
    let mut left = words;
    parts.iter().map(move |part| {
        let (span, rest) = left.split_at_checked(part.width(left)).unwrap_or_default();
        left = rest;
        (part, span)
    })
}

fn end(parts: &'static [Part], words: &Words) -> Option<usize> {
    spans(parts, words).try_fold(0, |end, (part, span)| {
        let bound = part.admits(span) && (*part == Part::Rest || !span.is_empty());
        bound.then_some(end + span.len())
    })
}

fn listed_as(list: &'static [&'static str], word: &str) -> Option<&'static str> {
    let mut words = list.iter().filter(|known| known.eq_ignore_ascii_case(word));
    words.next().copied()
}

impl Piece {
    fn size(&self) -> usize {
        match self {
            Piece::Text(text) => text.len(),
            Piece::Value(_) | Piece::Capitals(_) | Piece::Given(_) => VALUE,
        }
    }

    fn render<'c>(
        &self,
        pattern: &Pattern,
        candidate: &'c Candidate,
        found: &'c str,
        message: &mut String,
    ) {
        let value = |value| match value {
            Value::Part(at, listed) => pattern.part(at, listed, &candidate.words),
            Value::Found => found.into(),
            Value::Statement => written(&candidate.words),
        };
        match self {
            Piece::Text(text) => message.push_str(text),
            Piece::Given(given) => {
                let start = message.len();
                (candidate.given)(*given, message);
                if !matches!(given, Given::Held | Given::Lock | Given::Locks) {
                    shorten(message, start);
                }
            }
            Piece::Value(of) => message.push_str(&cut(value(*of))),
            Piece::Capitals(of) => message.push_str(&cut(value(*of)).to_uppercase()),
        }
    }
}

fn shorten(message: &mut String, start: usize) {
    let quoted = message.get(start..).unwrap_or_default();
    if let Some((end, _)) = quoted.char_indices().nth(QUOTED) {
        message.truncate(start + end);
        message.push('…');
    }
}

pub(crate) fn cut<'t>(text: impl Into<Cow<'t, str>>) -> Cow<'t, str> {
    let text = text.into();
    if text.len() <= QUOTED {
        return text;
    }
    let end = text.char_indices().nth(QUOTED).map(|(end, _)| end);
    match end.and_then(|end| text.split_at_checked(end)) {
        Some((start, _)) => format!("{start}…").into(),
        None => text,
    }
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
