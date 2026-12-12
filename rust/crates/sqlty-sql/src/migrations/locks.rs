use std::cell::LazyCell;
use std::cmp::Reverse;
use std::fmt::{self, Write};

use rustc_hash::FxHashMap;
use sqlparser::ast::LockTableMode;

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
    Every,
}

impl On {
    pub(super) fn table(&self) -> Option<&str> {
        match self {
            On::Table(table) | On::Indexes(table) | On::Index(_, Some(table)) => Some(table),
            On::Index(_, None) | On::TableOf(_) | On::Every => None,
        }
    }

    fn owner(&self) -> Option<Option<&str>> {
        match self {
            On::Index(_, owner) => Some(owner.as_deref()),
            _ => None,
        }
    }
}

impl fmt::Display for On {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            On::Table(name) | On::Index(name, _) => write!(f, "`{name}`"),
            On::Indexes(table) => write!(f, "the indexes of `{table}`"),
            On::TableOf(index) => write!(f, "the table of `{index}`"),
            On::Every => f.write_str("every table"),
        }
    }
}

#[derive(Clone)]
pub(super) struct Lock {
    pub(super) mode: Mode,
    pub(super) on: On,
}

impl Lock {
    pub(super) fn held(&self) -> Option<(String, Mode)> {
        let mode = match self.on {
            On::Table(_) => self.mode,
            _ => Mode::Share,
        };
        Some((self.on.table()?.to_string(), mode))
    }
}

pub(super) type Lazy<'a> = LazyCell<Locks, &'a dyn Fn() -> Locks>;

#[derive(Default)]
pub(super) struct Locks {
    pub(super) all: Vec<Lock>,
    at: FxHashMap<On, usize>,
}

impl Locks {
    pub(super) fn take(&mut self, on: On, mode: Mode) {
        match self.at.get(&on) {
            Some(&at) => self.all[at].mode = self.all[at].mode.max(mode),
            None => {
                self.at.insert(on.clone(), self.all.len());
                self.all.push(Lock { mode, on });
            }
        }
    }

    pub(super) fn holds(&self, table: &str) -> bool {
        self.at.contains_key(&On::Table(table.to_string()))
    }

    pub(super) fn len(&self) -> usize {
        self.all.len()
    }

    pub(super) fn clear(&mut self) {
        self.all.clear();
        self.at.clear();
    }

    pub(super) fn describe(&self) -> String {
        describe(&self.all)
    }

    pub(super) fn about(&self, tables: &[&str]) -> String {
        describe(
            self.all
                .iter()
                .filter(|lock| lock.on.table().is_some_and(|table| tables.contains(&table))),
        )
    }
}

fn describe<'a>(locks: impl IntoIterator<Item = &'a Lock>) -> String {
    let mut locks: Vec<&Lock> = locks.into_iter().collect();
    locks.sort_by_key(|lock| Reverse(lock.mode));
    let mut text = String::new();
    for group in locks.chunk_by(|a, b| a.mode == b.mode && a.on.owner() == b.on.owner()) {
        let (mode, blocks) = group[0].mode.words();
        let separator = if text.is_empty() { "" } else { ", " };
        let _ = write!(text, "{separator}{mode} lock on {}", group[0].on);
        for lock in &group[1..] {
            let _ = write!(text, " and {}", lock.on);
        }
        let _ = write!(text, " blocks {blocks}");
        let _ = match group[0].on.owner() {
            Some(Some(table)) => write!(text, " of `{table}`"),
            Some(None) => write!(text, " of its table"),
            None => Ok(()),
        };
    }
    text
}
