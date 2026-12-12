use std::cell::LazyCell;
use std::cmp::Reverse;
use std::fmt::{self, Write};

use rustc_hash::{FxHashMap, FxHashSet};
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
            On::Table(name) | On::Index(name, _) => write!(f, "`{name}`"),
            On::Indexes(table) => write!(f, "the indexes of `{table}`"),
            On::TableOf(index) => write!(f, "the table of `{index}`"),
            On::IndexesIn(Some(schema)) => write!(f, "the indexes of every table in `{schema}`"),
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

#[derive(Default)]
pub(super) struct Locks {
    pub(super) all: Vec<Lock>,
    at: FxHashMap<On, usize>,
    tables: FxHashSet<String>,
}

impl Locks {
    pub(super) fn take(&mut self, on: On, mode: Mode) {
        match self.at.get(&on).and_then(|&at| self.all.get_mut(at)) {
            Some(held) => held.mode = held.mode.max(mode),
            None => {
                if let Some(table) = on.table() {
                    self.tables.insert(table.to_string());
                }
                self.at.insert(on.clone(), self.all.len());
                self.all.push(Lock { mode, on });
            }
        }
    }

    pub(super) fn holds(&self, table: &str) -> bool {
        self.tables.contains(table)
    }

    pub(super) fn tables(&self) -> usize {
        self.tables.len()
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
        self.tables.clear();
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
        let Some((first, rest)) = group.split_first() else {
            continue;
        };
        let (mode, blocks) = first.mode.words();
        let separator = if text.is_empty() { "" } else { ", " };
        let _ = write!(text, "{separator}{mode} lock on {}", first.on);
        for lock in rest {
            let _ = write!(text, " and {}", lock.on);
        }
        let _ = write!(text, " blocks {blocks}");
        let _ = match first.on.owner() {
            Some(Some(table)) => write!(text, " of `{table}`"),
            Some(None) => write!(text, " of its table"),
            None => Ok(()),
        };
    }
    text
}
