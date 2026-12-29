use std::collections::{BTreeMap, BTreeSet};

use super::{Part, Pattern, Subject};

include!("slot.rs");

type State = Vec<Option<At>>;

#[derive(Clone, PartialEq, Eq, PartialOrd, Ord)]
enum At {
    Part(usize),
    Named(usize),
    Excepted(usize),
    Dotted(usize),
    Rest {
        seen: bool,
        open: BTreeSet<(usize, usize)>,
    },
    Done,
}

impl Part {
    fn admits(&self, word: &str) -> bool {
        match self {
            Part::Word(expected) => word == expected,
            Part::Any { among, except, .. } => {
                (among.is_empty() || among.iter().any(|known| known == word))
                    && !except.iter().any(|known| known == word)
            }
            Part::Rest => true,
        }
    }

    pub(super) fn is_open(&self) -> bool {
        matches!(self, Part::Any { among, .. } if among.is_empty())
    }
}

impl Pattern {
    fn enter(&self, at: usize) -> At {
        match self.parts.get(at) {
            Some(Part::Rest) if self.contains.is_empty() && self.lacks.is_empty() => At::Done,
            Some(Part::Rest) => At::Rest {
                seen: false,
                open: BTreeSet::new(),
            },
            _ => At::Part(at),
        }
    }

    fn step(&self, at: &At, word: &str) -> Option<At> {
        match at {
            At::Done => Some(At::Done),
            At::Named(part) | At::Excepted(part) if word == "." => Some(At::Dotted(*part)),
            At::Named(part) => self.step(&self.enter(part + 1), word),
            At::Excepted(_) => None,
            At::Dotted(part) => Some(At::Named(*part)),
            At::Part(at) => match self.parts.get(*at) {
                None => (word == "(").then_some(At::Done),
                Some(part) if part.is_open() && part.admits(word) => Some(At::Named(*at)),
                Some(part) if part.is_open() => Some(At::Excepted(*at)),
                Some(part) => part.admits(word).then(|| self.enter(at + 1)),
            },
            At::Rest { seen, open } => self.search(*seen, open, word),
        }
    }

    fn search(&self, seen: bool, open: &BTreeSet<(usize, usize)>, word: &str) -> Option<At> {
        let sequences: Vec<&Vec<Part>> = self.contains.iter().chain(&self.lacks).collect();
        let starts = (0..sequences.len()).map(|sequence| (sequence, 0));
        let part = |&(sequence, at): &(usize, usize)| sequences.get(sequence)?.get(at);
        let admitted = open.iter().copied().chain(starts);
        let admitted = admitted.filter(|place| part(place).is_some_and(|part| part.admits(word)));
        let (ended, going): (BTreeSet<_>, BTreeSet<_>) =
            admitted.partition(|&(sequence, at)| part(&(sequence, at + 1)).is_none());
        let wanted = |&(sequence, _): &(usize, usize)| sequence < self.contains.len();
        if !ended.iter().all(wanted) {
            return None;
        }
        let seen = seen || !ended.is_empty();
        let going = going.into_iter().filter(|place| !(seen && wanted(place)));
        match seen && self.lacks.is_empty() {
            true => Some(At::Done),
            false => Some(At::Rest {
                seen,
                open: going.map(|(sequence, at)| (sequence, at + 1)).collect(),
            }),
        }
    }

    fn accepts(&self, at: &At) -> bool {
        match at {
            At::Done => true,
            At::Named(part) | At::Dotted(part) => self.accepts(&self.enter(part + 1)),
            At::Excepted(_) => false,
            At::Part(at) => *at == self.parts.len(),
            At::Rest { seen, .. } => *seen || self.contains.is_empty(),
        }
    }
}

pub(super) fn generate(patterns: &[Pattern]) -> String {
    let mut words = BTreeSet::from([".", "("]);
    for pattern in patterns {
        let sequences = pattern.contains.iter().chain(&pattern.lacks);
        for part in sequences.chain([&pattern.parts]).flatten() {
            match part {
                Part::Word(word) => drop(words.insert(word)),
                Part::Any { among, except, .. } => {
                    words.extend(among.iter().chain(except).map(String::as_str));
                }
                Part::Rest => {}
            }
        }
    }
    let alphabet: Vec<&str> = std::iter::once("").chain(words).collect();
    let (states, rows) = explored(patterns, &alphabet);
    let mut classes: Vec<Vec<usize>> = Vec::new();
    let mut classified: Vec<(&str, usize)> = Vec::new();
    for (column, word) in alphabet.iter().enumerate() {
        let targets: Vec<usize> = rows
            .iter()
            .filter_map(|row| row.get(column).copied())
            .collect();
        let class = classes.iter().position(|known| *known == targets);
        let class = class.unwrap_or(classes.len());
        if class == classes.len() {
            classes.push(targets);
        }
        if class > 0 {
            classified.push((word, class));
        }
    }
    let rendered = states.iter().enumerate().map(|(at, state)| {
        let next: Vec<usize> = classes.iter().filter_map(|targets| targets.get(at).copied()).collect();
        let accepts = ids(state.iter().zip(patterns).map(|(at, pattern)| {
            at.as_ref().is_some_and(|at| pattern.accepts(at))
        }));
        let live = ids(state.iter().map(Option::is_some));
        let last = state.iter().flatten().all(|at| *at == At::Done);
        let leaving = classified.iter().filter(|(_, class)| next.get(*class) != Some(&at));
        let initials = leaving.filter_map(|(word, _)| word.bytes().next());
        let wakes = match next.first() == Some(&at) {
            true => initials.fold(0, |wakes, initial| wakes | 1u32 << (initial % 32)),
            false => u32::MAX,
        };
        format!("    State {{ last: {last}, wakes: {wakes}, live: &{live:?}, accepts: &{accepts:?}, next: {next:?} }},\n")
    });
    let rendered: String = rendered.collect();
    let (seed, words) = hashed(&classified);
    let longest = classified.iter().map(|(word, _)| word.len()).max();
    format!(
        "static STATES: [State; {}] = [\n{rendered}];\n\nconst CLASSES: usize = {};\n\nconst LONGEST: usize = {};\n\nconst SEED: u32 = {seed};\n\nstatic WORDS: [(&str, usize); {}] = {words:?};\n",
        states.len(),
        classes.len(),
        longest.unwrap_or_default(),
        words.len(),
    )
}

fn explored(patterns: &[Pattern], alphabet: &[&str]) -> (Vec<State>, Vec<Vec<usize>>) {
    let started = |statements: bool| -> State {
        let subjects = patterns.iter().map(|pattern| pattern.subject);
        let starts = subjects.map(|subject| (subject == Subject::Statement) == statements);
        starts.map(|starts| starts.then_some(At::Part(0))).collect()
    };
    let mut states = vec![started(true), started(false)];
    let mut known: BTreeMap<State, usize> = states.iter().cloned().zip(0..).collect();
    let mut rows: Vec<Vec<usize>> = Vec::new();
    while let Some(state) = states.get(rows.len()).cloned() {
        let row = alphabet.iter().map(|word| {
            let next = state.iter().zip(patterns);
            let next: State = next
                .map(|(at, pattern)| pattern.step(at.as_ref()?, word))
                .collect();
            *known.entry(next).or_insert_with_key(|next| {
                states.push(next.clone());
                states.len() - 1
            })
        });
        rows.push(row.collect());
    }
    (states, rows)
}

fn ids(which: impl Iterator<Item = bool>) -> Vec<usize> {
    which
        .enumerate()
        .filter_map(|(id, holds)| holds.then_some(id))
        .collect()
}

fn hashed<'w>(classified: &[(&'w str, usize)]) -> (u32, Vec<(&'w str, usize)>) {
    let least = (4 * classified.len()).next_power_of_two();
    let mut tries = (0..).flat_map(|times| (1..4096).map(move |seed| (least << times, seed)));
    let placed = tries.find_map(|(size, seed)| {
        let mut words = vec![("", 0); size];
        for &(word, class) in classified {
            let place = words.get_mut(slot(word.as_bytes(), seed, size))?;
            if place.1 > 0 {
                return None;
            }
            *place = (word, class);
        }
        Some((seed, words))
    });
    placed.unwrap_or_default()
}
