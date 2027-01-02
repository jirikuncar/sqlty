use std::collections::BTreeSet;
use std::ops::Range;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{CreateView, Statement};

use crate::analyzer::{Nullability, SqlDialect};
use crate::column::{Column, Nulls};
use crate::ddl;

use super::names::lookup_type;
use super::read::parse_view;
use super::state::{Loader, RawOverloads, RawReturn, RawTable, Rel};

const ANY_CHECK: u32 = 0;

#[derive(Clone)]
pub(super) struct ViewQuery {
    order: u32,
    written: u32,
    path: Arc<Vec<String>>,
    at: Range<usize>,
    sources: Vec<String>,
}

#[derive(Clone, Default)]
pub(super) struct Losses {
    pub(super) queries: FxHashMap<String, ViewQuery>,
    readers: FxHashMap<String, Vec<String>>,
    outdated: FxHashMap<String, u32>,
    pub(super) moved: FxHashMap<String, String>,
    returns: FxHashMap<String, BTreeSet<String>>,
    pub(super) linked: FxHashSet<String>,
    lost: BTreeSet<String>,
    pub(super) source: Arc<str>,
}

impl ViewQuery {
    fn parse(&self, source: &str, dialect: SqlDialect) -> Option<Statement> {
        let text = source.get(self.at.clone())?;
        let statements = ddl::split_statements(text, matches!(dialect, SqlDialect::MySql(_)));
        parse_view(statements.first()?, dialect)
    }
}

pub(super) fn rows_of(function: &str) -> String {
    format!("{function}()")
}

pub(super) fn lost_values(old: &RawTable, new: &RawTable, unnamed: bool) -> Vec<u32> {
    let every = new.unknown || (unnamed && !new.names_checks());
    let held: FxHashMap<u32, _> = new.columns.iter().map(|c| (c.number, &c.values)).collect();
    let lost = old
        .columns
        .iter()
        .filter(|c| every || (held.get(&c.number)).is_some_and(|values| **values != c.values));
    let checked = (old.checks != new.checks).then_some(ANY_CHECK);
    lost.map(|c| c.number).chain(checked).collect()
}

pub(super) fn proves_less(old: &RawTable, new: &RawTable) -> bool {
    let not_null: FxHashMap<u32, bool> =
        new.columns.iter().map(|c| (c.number, c.not_null)).collect();
    let mut required = old.columns.iter().filter(|c| c.not_null);
    old.unknown
        || new.unknown
        || required.any(|c| not_null.get(&c.number) == Some(&false))
        || old.nonnull_groups != new.nonnull_groups
        || old.checks != new.checks
        || old.foreign_keys != new.foreign_keys
}

impl Loader {
    pub(super) fn remember_view(
        &mut self,
        key: &str,
        path: &Arc<Vec<String>>,
        sources: Vec<String>,
        columns: &[Column],
    ) {
        if self.losses.source.is_empty() || !columns.iter().any(proven) {
            self.losses.queries.remove(key);
            return;
        }
        self.numbered += 1;
        let query = ViewQuery {
            order: (self.losses.queries.get(key)).map_or(self.numbered, |known| known.order),
            written: self.numbered,
            path: Arc::clone(path),
            at: self.at.clone(),
            sources,
        };
        for source in &query.sources {
            if let Some(function) = source.strip_suffix("()") {
                self.link(function, path);
            }
            let readers = self.losses.readers.entry(source.clone()).or_default();
            readers.push(key.to_string());
        }
        self.losses.queries.insert(key.to_string(), query);
    }

    fn link(&mut self, function: &str, path: &[String]) {
        if !self.losses.linked.insert(function.to_string()) {
            return;
        }
        let overloads = self.functions.get(function).into_iter();
        for overload in overloads.flat_map(RawOverloads::iter) {
            let (RawReturn::Scalar(ty) | RawReturn::SetOf(ty)) = &overload.returns else {
                continue;
            };
            if let Some(source) = lookup_type(&self.relations, path, ty, self.dialect) {
                let returned = self.losses.returns.entry(source.to_string()).or_default();
                returned.insert(function.to_string());
            }
        }
    }

    pub(super) fn move_view(&mut self, from: &str, to: &str) {
        let Some(query) = self.losses.queries.remove(from) else {
            self.losses.queries.remove(to);
            return;
        };
        for source in &query.sources {
            let readers = self.losses.readers.entry(source.clone()).or_default();
            readers.push(to.to_string());
        }
        self.losses.queries.insert(to.to_string(), query);
    }

    pub(super) fn outdate_readers(&mut self, source: &str) {
        if self.losses.lost.remove(source) {
            let direct = self.readers_of(source);
            self.retype(&direct.iter().cloned().collect());
            for (_, view) in direct {
                self.lose(&view);
            }
        }
        self.numbered += 1;
        self.losses
            .outdated
            .insert(source.to_string(), self.numbered);
    }

    pub(super) fn lose(&mut self, relation: &str) {
        let mut name = Some(relation.to_string());
        while let Some(lost) = name.filter(|name| !self.losses.lost.contains(name)) {
            name = self.losses.moved.get(&lost).cloned();
            self.losses.lost.insert(lost);
        }
    }

    pub(super) fn settle_losses(&mut self) {
        let mut found = std::mem::take(&mut self.losses.lost);
        let mut views = BTreeSet::new();
        while let Some(source) = found.pop_first() {
            for view in self.readers_of(&source) {
                let mut name = views.insert(view.clone()).then_some(view.1);
                while let Some(lost) = name.filter(|name| !found.contains(name)) {
                    name = self.losses.moved.get(&lost).cloned();
                    found.insert(lost);
                }
            }
        }
        self.retype(&views);
        self.losses = Losses::default();
    }

    fn readers_of(&mut self, source: &str) -> Vec<(u32, String)> {
        let queries = &self.losses.queries;
        let functions = self.losses.returns.get(source).into_iter().flatten();
        let mut found = Vec::new();
        for name in functions
            .map(|key| rows_of(key))
            .chain([source.to_string()])
        {
            if let Some(readers) = self.losses.readers.get_mut(&name) {
                readers.retain(|key| queries.contains_key(key));
                let ordered = readers.iter().filter_map(|key| queries.get_key_value(key));
                found.extend(ordered.map(|(key, query)| (query.order, key.clone())));
            }
        }
        found
    }

    fn retype(&mut self, views: &BTreeSet<(u32, String)>) {
        let current = self.search_path.clone();
        let queries: Vec<_> = (views.iter())
            .filter_map(|(_, key)| self.losses.queries.remove_entry(key))
            .collect();
        for (key, query) in queries {
            let columns = self.typed_again(&query);
            if self.keep_proven(&key, &columns) {
                self.losses.queries.insert(key, query);
            }
        }
        if self.search_path != current {
            self.set_search_path(current);
        }
    }

    fn typed_again(&mut self, query: &ViewQuery) -> Vec<Column> {
        let renamed = |source| self.losses.outdated.get(source) > Some(&query.written);
        match query.parse(&self.losses.source, self.dialect) {
            Some(Statement::CreateView(view)) if !query.sources.iter().any(renamed) => {
                self.typed_in(&view, query)
            }
            _ => Vec::new(),
        }
    }

    fn typed_in(&mut self, view: &CreateView, query: &ViewQuery) -> Vec<Column> {
        if *self.search_path != **query.path {
            self.set_search_path(query.path.to_vec());
        }
        if self.view_sources(&view.query, &query.path).0.as_ref() != Some(&query.sources) {
            return Vec::new();
        }
        let (typer, dialect) = (self.view_typer, self.dialect);
        typer(self.snapshot(), dialect, view)
    }

    fn keep_proven(&mut self, key: &str, typed: &[Column]) -> bool {
        let typed: FxHashMap<&str, &Column> = typed.iter().map(|c| (c.name.as_str(), c)).collect();
        self.refresh_relation(key.to_string());
        let view = self.relations.get_mut(key).and_then(Rel::view_mut);
        let mut kept = false;
        for column in view.into_iter().flatten().filter(|c| proven(c)) {
            let now = typed.get(column.name.as_str());
            column.set_nulls(now.map_or(Nulls::UNKNOWN, |now| now.nulls()));
            kept |= proven(column);
        }
        kept
    }
}

fn proven(column: &Column) -> bool {
    column.nullability == Nullability::NonNull
}
