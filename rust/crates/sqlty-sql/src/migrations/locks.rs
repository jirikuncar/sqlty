use std::cell::LazyCell;
use std::cmp::Reverse;
use std::fmt::{self, Write};

use rustc_hash::FxHashMap;
use sqlparser::ast::LockTableMode;

use crate::rule_patterns::cut;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Mode {
    Share,
    ShareRowExclusive,
    Exclusive,
    AccessExclusive,
}

impl Mode {
    pub(super) fn of(mode: Option<&LockTableMode>) -> Option<Mode> {
        match mode {
            None | Some(LockTableMode::AccessExclusive) => Some(Mode::AccessExclusive),
            Some(LockTableMode::Exclusive) => Some(Mode::Exclusive),
            Some(LockTableMode::ShareRowExclusive) => Some(Mode::ShareRowExclusive),
            Some(LockTableMode::Share) => Some(Mode::Share),
            Some(_) => None,
        }
    }

    fn words(self) -> (&'static str, &'static str) {
        match self {
            Mode::AccessExclusive => ("ACCESS EXCLUSIVE", "reads and writes"),
            Mode::Exclusive => ("EXCLUSIVE", "writes and `SELECT ... FOR UPDATE/SHARE`"),
            Mode::ShareRowExclusive => ("SHARE ROW EXCLUSIVE", "writes"),
            Mode::Share => ("SHARE", "writes"),
        }
    }
}

#[derive(Clone, PartialEq, Eq, Hash)]
pub(super) enum On {
    Table(String),
    Indexes(String),
    Index(String, Option<String>),
    TableOf(String),
    IndexesIn(Option<String>),
    Every,
}

impl On {
    pub(super) fn table(&self) -> Option<&str> {
        match self {
            On::Table(table) | On::Indexes(table) | On::Index(_, Some(table)) => Some(table),
            On::Index(_, None) | On::TableOf(_) | On::IndexesIn(_) | On::Every => None,
        }
    }

    fn owner(&self) -> Option<Option<&str>> {
        match self {
            On::Index(_, owner) => Some(owner.as_deref()),
            On::Table(_) | On::Indexes(_) | On::TableOf(_) | On::IndexesIn(_) | On::Every => None,
        }
    }
}

impl fmt::Display for On {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            On::Table(name) | On::Index(name, _) => write!(f, "`{}`", cut(name)),
            On::Indexes(table) => write!(f, "the indexes of `{}`", cut(table)),
            On::TableOf(index) => write!(f, "the table of `{}`", cut(index)),
            On::IndexesIn(Some(schema)) => {
                write!(f, "the indexes of every table in `{}`", cut(schema))
            }
            On::IndexesIn(None) => f.write_str("the indexes of every table"),
            On::Every => f.write_str("every table"),
        }
    }
}

#[derive(Clone)]
pub(super) struct Lock {
    pub(super) mode: Mode,
    pub(super) on: On,
}

pub(super) type Lazy<'a> = LazyCell<Locks, &'a dyn Fn() -> Locks>;

const SCANNED: usize = 8;

#[derive(Default)]
pub(super) struct Locks {
    pub(super) all: Vec<Lock>,
    at: FxHashMap<On, usize>,
    on: FxHashMap<String, Vec<usize>>,
    tables: usize,
}

impl Locks {
    pub(super) fn take(&mut self, on: On, mode: Mode) {
        let at = match self.all.len() <= SCANNED {
            true => self.all.iter().position(|lock| lock.on == on),
            false => self.at.get(&on).copied(),
        };
        if let Some(held) = at.and_then(|at| self.all.get_mut(at)) {
            held.mode = held.mode.max(mode);
            return;
        }
        let new = on.table().is_some_and(|table| !self.holds(table));
        self.tables += usize::from(new);
        self.all.push(Lock { mode, on });
        let unindexed = match self.all.len() {
            ..=SCANNED => self.all.len(),
            count if count == SCANNED + 1 => 0,
            count => count - 1,
        };
        for (at, lock) in self.all.iter().enumerate().skip(unindexed) {
            self.at.insert(lock.on.clone(), at);
            if let Some(table) = lock.on.table() {
                self.on.entry(table.to_string()).or_default().push(at);
            }
        }
    }

    pub(super) fn holds(&self, table: &str) -> bool {
        match self.all.len() <= SCANNED {
            true => self.all.iter().any(|lock| lock.on.table() == Some(table)),
            false => self.on.contains_key(table),
        }
    }

    pub(super) fn tables(&self) -> usize {
        self.tables
    }

    pub(super) fn is_empty(&self) -> bool {
        self.all.is_empty()
    }

    pub(super) fn is_one_table(&self) -> bool {
        matches!(
            self.all.as_slice(),
            [Lock {
                on: On::Table(_),
                ..
            }]
        )
    }

    pub(super) fn clear(&mut self) {
        self.all.clear();
        self.at.clear();
        self.on.clear();
        self.tables = 0;
    }

    pub(super) fn describe(&self) -> String {
        let mut text = String::new();
        self.write(&mut text);
        text
    }

    pub(super) fn write(&self, text: &mut String) {
        describe(&self.all, text);
    }

    pub(super) fn about(&self, tables: &[&str]) -> String {
        let mut text = String::new();
        self.write_about(tables, &mut text);
        text
    }

    pub(super) fn write_about(&self, tables: &[&str], text: &mut String) {
        if self.all.len() <= SCANNED {
            let on = |lock: &&Lock| lock.on.table().is_some_and(|table| tables.contains(&table));
            return describe(self.all.iter().filter(on), text);
        }
        let found = tables.iter().filter_map(|table| self.on.get(*table));
        let mut found: Vec<usize> = found.flatten().copied().collect();
        found.sort_unstable();
        found.dedup();
        describe(found.into_iter().filter_map(|at| self.all.get(at)), text);
    }
}

fn describe<'a>(locks: impl IntoIterator<Item = &'a Lock>, text: &mut String) {
    let mut locks: Vec<&Lock> = locks.into_iter().collect();
    locks.sort_by_key(|lock| Reverse(lock.mode));
    let start = text.len();
    let groups = locks.chunk_by(|a, b| a.mode == b.mode && a.on.owner() == b.on.owner());
    for (first, rest) in groups.filter_map(<[_]>::split_first) {
        let (mode, blocks) = first.mode.words();
        let separator = if text.len() == start { "" } else { ", " };
        let _ = write!(text, "{separator}{mode} lock on {}", first.on);
        for lock in rest {
            let _ = write!(text, " and {}", lock.on);
        }
        let _ = write!(text, " blocks {blocks}");
        let _ = match first.on.owner() {
            Some(Some(table)) => write!(text, " of `{}`", cut(table)),
            Some(None) => write!(text, " of its table"),
            None => Ok(()),
        };
    }
}
