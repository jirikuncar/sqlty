use std::collections::BTreeSet;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::CreateView;

use crate::analyzer::Nullability;
use crate::column::{Column, Nulls};

use super::state::{Loader, RawTable, Rel};

#[derive(Clone)]
pub(super) struct ViewQuery {
    order: u32,
    size: usize,
    path: Arc<Vec<String>>,
    view: Option<Arc<CreateView>>,
}

pub(super) struct Losses {
    values: Option<FxHashSet<u32>>,
    relations: Vec<String>,
}

impl Losses {
    pub(super) fn none() -> Self {
        Losses {
            values: Some(FxHashSet::default()),
            relations: Vec::new(),
        }
    }

    pub(super) fn of(relation: &str) -> Self {
        Losses {
            relations: vec![relation.to_string()],
            ..Losses::none()
        }
    }

    pub(super) fn note(&mut self, key: &str, old: &RawTable, new: &RawTable, unnamed: bool) {
        if proves_less(old, new) {
            self.relations.push(key.to_string());
        }
        match &mut self.values {
            Some(values) if !old.unknown => values.extend(lost_values(old, new, unnamed)),
            _ if unnamed => self.values = None,
            _ => {}
        }
    }
}

fn lost_values(old: &RawTable, new: &RawTable, unnamed: bool) -> Vec<u32> {
    let every = new.unknown || (unnamed && !new.names_checks()) || old.checks != new.checks;
    let held: FxHashMap<u32, _> = new.columns.iter().map(|c| (c.number, &c.values)).collect();
    old.columns
        .iter()
        .filter(|c| {
            every
                || held
                    .get(&c.number)
                    .is_some_and(|values| **values != c.values)
        })
        .map(|c| c.number)
        .collect()
}

fn proves_less(old: &RawTable, new: &RawTable) -> bool {
    let not_null: FxHashMap<u32, bool> =
        new.columns.iter().map(|c| (c.number, c.not_null)).collect();
    let mut required = old.columns.iter().filter(|c| c.not_null);
    old.unknown
        || new.unknown
        || required.any(|c| not_null.get(&c.number) == Some(&false))
        || (old.nonnull_groups.iter()).any(|group| !new.nonnull_groups.contains(group))
        || old.checks.iter().any(|check| !new.checks.contains(check))
        || (old.foreign_keys.iter()).any(|key| !new.foreign_keys.contains(key))
}

impl Loader {
    pub(super) fn remember_view(
        &mut self,
        key: &str,
        view: &Arc<CreateView>,
        sources: Vec<String>,
        columns: &[Column],
    ) {
        if !columns.iter().any(proven) {
            self.view_queries.remove(key);
            return;
        }
        self.numbered += 1;
        let order = (self.view_queries.get(key)).map_or(self.numbered, |known| known.order);
        let query = ViewQuery {
            order,
            size: self.at.len(),
            path: Arc::new(self.search_path.clone()),
            view: Some(Arc::clone(view)),
        };
        self.view_queries.insert(key.to_string(), query);
        for source in sources {
            let readers = self.view_readers.entry(source).or_default();
            readers.insert(key.to_string());
        }
    }

    pub(super) fn outdate_view_queries(&mut self, source: &str) {
        for reader in self.view_readers.get(source).into_iter().flatten() {
            if let Some(query) = self.view_queries.get_mut(reader) {
                query.view = None;
            }
        }
    }

    pub(super) fn apply_losses(&mut self, losses: &Losses) {
        self.forget_view_values(losses.values.as_ref());
        let mut waiting: BTreeSet<(u32, String)> = BTreeSet::new();
        for relation in &losses.relations {
            waiting.extend(self.readers_of(relation));
        }
        while let Some((_, key)) = waiting.pop_first() {
            if self.retype_view(&key) {
                waiting.extend(self.readers_of(&key));
            }
        }
    }

    fn readers_of(&self, source: &str) -> Vec<(u32, String)> {
        let readers = self.view_readers.get(source).into_iter().flatten();
        readers
            .filter_map(|key| Some((self.view_queries.get(key)?.order, key.clone())))
            .collect()
    }

    fn retype_view(&mut self, key: &str) -> bool {
        let Some(query) = self.view_queries.get(key).cloned() else {
            return false;
        };
        self.written += query.size;
        let typed = match query.view {
            Some(view) if !self.exhausted() => self.typed_in(&view, &query.path),
            _ => Vec::new(),
        };
        let Some(Rel::View(columns)) = self.relations.get_mut(key) else {
            return false;
        };
        let mut changed = false;
        for column in columns.iter_mut().filter(|column| proven(column)) {
            let now = typed.iter().find(|now| now.name == column.name);
            let nulls = now.map_or(Nulls::UNKNOWN, Column::nulls);
            changed |= nulls.row != Nullability::NonNull;
            column.set_nulls(nulls);
        }
        self.stale_relations.insert(key.to_string());
        changed
    }

    fn typed_in(&mut self, view: &CreateView, path: &[String]) -> Vec<Column> {
        let current = self.search_path.clone();
        if current != path {
            self.set_search_path(path.to_vec());
        }
        let (typer, dialect) = (self.view_typer, self.dialect);
        let columns = typer(self.snapshot(), dialect, view);
        if current != path {
            self.set_search_path(current);
        }
        columns
    }
}

fn proven(column: &Column) -> bool {
    column.nullability == Nullability::NonNull
}
