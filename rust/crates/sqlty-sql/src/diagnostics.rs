//! Why a name, function, type or construct could not be resolved while inferring a query.
//!
//! The analyzer records a [`NameDiagnostic`] whenever a result column ends up untyped, so
//! every untyped column has a reason; those of subqueries and CTEs join their query's.

use std::cell::RefCell;
use std::fmt::Write as _;
use std::hash::BuildHasher as _;
use std::ops::Range;
use std::rc::Rc;

use rustc_hash::{FxBuildHasher, FxHashMap};
use sqlparser::tokenizer::Span;

pub use sqlty_rules::Rule;

use crate::rule_patterns::Match;

/// What an `unknown-type` message ends with; a host checking another language names its
/// own types in its place.
pub const NO_HOST_TYPE: &str = "Python type";

/// One reason a table, column, function, type or construct is not typed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NameDiagnostic {
    /// The rule the diagnostic belongs to.
    pub rule: Rule,
    /// What could not be resolved and why, for the user.
    pub message: String,
    /// The bytes of the query it is about, when the analyzer knows where that is written:
    /// the name of an unknown table, column or function.
    pub span: Option<Range<usize>>,
    /// What to write at `span` to fix it: the closest column of an unknown one.
    pub replacement: Option<String>,
    /// The table it is about, as the query names it: the unknown table, or the one table an
    /// unknown column was looked up in.
    pub table: Option<String>,
    /// The column it is about: an unknown or ambiguous column, as the query spells it.
    pub column: Option<String>,
    /// A rule reporting the same mistake: where it is on, this diagnostic is not shown.
    pub shadowed_by: Option<Rule>,
    /// Other places of the query it is about, each with what is there: the tables an
    /// ambiguous column is in.
    pub related: Vec<Related>,
    pub(crate) cut: u64,
}

/// A place of the query a diagnostic points at besides its own.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Related {
    /// What is there, for the user: "column `id` is here".
    pub message: String,
    /// Its bytes in the query, when known.
    pub span: Option<Range<usize>>,
    pub(crate) at: Span,
}

impl Related {
    pub(crate) fn new(at: Span, message: impl Into<String>) -> Self {
        Related {
            message: message.into(),
            span: None,
            at,
        }
    }
}

impl NameDiagnostic {
    pub(crate) fn new(rule: Rule, message: impl Into<String>) -> Self {
        found(rule, message.into())
    }

    pub(crate) fn matched(found: Match) -> Self {
        NameDiagnostic {
            cut: found.cut,
            ..NameDiagnostic::new(found.rule, found.message)
        }
    }

    fn identity(&self) -> (Rule, &str, u64) {
        (self.rule, &self.message, self.cut)
    }

    fn key(&self) -> u64 {
        FxBuildHasher.hash_one(self.identity())
    }
}

const MAX_COMPARED: usize = 1 << 16;

#[derive(Default)]
struct Inner {
    enabled: bool,
    items: Vec<(NameDiagnostic, Span)>,
    recorded: FxHashMap<u64, usize>,
    at: Vec<Span>,
    explained: usize,
    compared: usize,
    suggested: FxHashMap<String, u64>,
    probing: bool,
    probe: Option<Vec<crate::editor::Candidate>>,
    names: Option<Vec<(Span, crate::editor::Highlight)>>,
}

impl Inner {
    fn drop_since(&mut self, start: usize, keep: impl Fn(Rule) -> bool) {
        if self
            .items
            .get(start..)
            .is_none_or(|tail| tail.iter().all(|(item, _)| keep(item.rule)))
        {
            return;
        }
        for (item, span) in self.items.split_off(start) {
            let key = item.key();
            if keep(item.rule) {
                self.recorded.insert(key, self.items.len());
                self.items.push((item, span));
            } else {
                self.recorded.remove(&key);
            }
        }
    }

    fn push_new(&mut self, item: NameDiagnostic) {
        let key = item.key();
        let known = self.recorded.get(&key).and_then(|&at| self.items.get(at));
        if known.is_some_and(|(known, _)| known.identity() == item.identity()) {
            return;
        }
        let at = self.at.last().copied().unwrap_or(Span::empty());
        self.recorded.insert(key, self.items.len());
        self.items.push((item, at));
    }
}

#[derive(Clone, Default)]
pub(crate) struct Diagnostics(Rc<RefCell<Inner>>);

impl Diagnostics {
    pub(crate) fn collecting() -> Self {
        Diagnostics(Rc::new(RefCell::new(Inner {
            enabled: true,
            ..Inner::default()
        })))
    }

    pub(crate) fn probing() -> Self {
        Diagnostics(Rc::new(RefCell::new(Inner {
            enabled: true,
            probing: true,
            ..Inner::default()
        })))
    }

    pub(crate) fn probed(&self) -> Option<Vec<crate::editor::Candidate>> {
        self.0.borrow_mut().probe.take()
    }

    pub(crate) fn probe(&self, candidates: impl FnOnce() -> Vec<crate::editor::Candidate>) {
        let mut inner = self.0.borrow_mut();
        if inner.enabled && inner.probe.is_none() {
            inner.probe = Some(candidates());
        }
    }

    pub(crate) fn naming() -> Self {
        Diagnostics(Rc::new(RefCell::new(Inner {
            enabled: true,
            names: Some(Vec::new()),
            ..Inner::default()
        })))
    }

    pub(crate) fn name(&self, span: Span, kind: crate::editor::Highlight) {
        let mut inner = self.0.borrow_mut();
        inner
            .names
            .iter_mut()
            .for_each(|names| names.push((span, kind)));
    }

    pub(crate) fn compares(&self, names: usize) -> bool {
        let mut inner = self.0.borrow_mut();
        inner.compared = inner.compared.saturating_add(names);
        inner.compared <= MAX_COMPARED
    }

    pub(crate) fn push_suggesting(&self, mut item: NameDiagnostic, meant: Option<&str>) {
        if let Some(meant) = meant {
            let plain = item.message.clone();
            let _ = write!(item.message, "; did you mean `{meant}`?");
            self.0.borrow_mut().suggested.insert(plain, item.key());
        } else if self.already_suggested(&item.message) {
            return self.explain_silently();
        }
        self.push(item);
    }

    fn already_suggested(&self, plain: &str) -> bool {
        let inner = self.0.borrow();
        let suggested = inner.suggested.get(plain);
        inner.compared > MAX_COMPARED
            && suggested.is_some_and(|key| inner.recorded.contains_key(key))
    }

    pub(crate) fn names_wanted(&self) -> bool {
        self.0.borrow().names.is_some()
    }

    pub(crate) fn members_wanted(&self) -> bool {
        let inner = self.0.borrow();
        inner.names.is_some() || inner.probing
    }

    pub(crate) fn names(&self) -> Vec<(Span, crate::editor::Highlight)> {
        self.0.borrow_mut().names.take().unwrap_or_default()
    }

    pub(crate) fn enabled(&self) -> bool {
        self.0.borrow().enabled
    }

    pub(crate) fn record(&self, rule: Rule, message: impl Into<String>) {
        self.record_about(rule, message, None, None);
    }

    pub(crate) fn record_about(
        &self,
        rule: Rule,
        message: impl Into<String>,
        table: Option<&str>,
        column: Option<&str>,
    ) {
        self.push(NameDiagnostic {
            table: table.map(str::to_string),
            column: column.map(str::to_string),
            ..found(rule, message.into())
        });
    }

    pub(crate) fn record_related(
        &self,
        rule: Rule,
        message: impl Into<String>,
        column: Option<&str>,
        related: Vec<Related>,
    ) {
        self.push(NameDiagnostic {
            column: column.map(str::to_string),
            related,
            ..found(rule, message.into())
        });
    }

    pub(crate) fn record_shadowed(&self, rule: Rule, message: impl Into<String>, by: Rule) {
        self.push(NameDiagnostic {
            shadowed_by: Some(by),
            ..found(rule, message.into())
        });
    }

    pub(crate) fn push(&self, item: NameDiagnostic) {
        self.add(item, 1);
    }

    pub(crate) fn warn(&self, item: NameDiagnostic) {
        self.add(item, 0);
    }

    fn add(&self, item: NameDiagnostic, explains: usize) {
        let mut inner = self.0.borrow_mut();
        if !inner.enabled {
            return;
        }
        inner.explained += explains;
        inner.push_new(item);
    }

    pub(crate) fn at(&self, span: Span) -> Option<At> {
        let mut inner = self.0.borrow_mut();
        inner.enabled.then(|| {
            inner.at.push(span);
            At(self.clone())
        })
    }

    pub(crate) fn explain_silently(&self) {
        self.add_explained(1);
    }

    pub(crate) fn add_explained(&self, count: usize) {
        let mut inner = self.0.borrow_mut();
        if inner.enabled {
            inner.explained += count;
        }
    }

    pub(crate) fn explained(&self) -> usize {
        self.0.borrow().explained
    }

    pub(crate) fn mark(&self) -> (usize, usize) {
        let inner = self.0.borrow();
        (inner.items.len(), inner.explained)
    }

    pub(crate) fn rewind(&self, (items, explained): (usize, usize)) {
        let mut inner = self.0.borrow_mut();
        inner.drop_since(items, |_| false);
        inner.explained = explained;
    }

    pub(crate) fn retain_since(&self, (items, _): (usize, usize), keep: impl Fn(Rule) -> bool) {
        self.0.borrow_mut().drop_since(items, keep);
    }

    pub(crate) fn take_located(&self) -> Vec<(NameDiagnostic, Span)> {
        std::mem::take(&mut self.0.borrow_mut().items)
    }
}

pub(crate) struct At(Diagnostics);

impl Drop for At {
    fn drop(&mut self) {
        (self.0).0.borrow_mut().at.pop();
    }
}

fn found(rule: Rule, message: String) -> NameDiagnostic {
    NameDiagnostic {
        rule,
        message,
        span: None,
        replacement: None,
        table: None,
        column: None,
        shadowed_by: None,
        related: Vec::new(),
        cut: 0,
    }
}
