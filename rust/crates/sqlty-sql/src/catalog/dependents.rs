use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashMap;

pub(super) type Reads = BTreeMap<String, BTreeSet<String>>;

#[derive(Clone, Default)]
pub(super) struct Dependents {
    reads: FxHashMap<String, Reads>,
    readers: FxHashMap<String, BTreeSet<String>>,
}

impl Dependents {
    pub(super) fn record(&mut self, view: &str, reads: Reads) {
        self.forget(view);
        for relation in reads.keys() {
            let readers = self.readers.entry(relation.clone()).or_default();
            readers.insert(view.to_string());
        }
        self.reads.insert(view.to_string(), reads);
    }

    pub(super) fn forget(&mut self, view: &str) {
        for relation in self.reads.remove(view).unwrap_or_default().into_keys() {
            if let Some(readers) = self.readers.get_mut(&relation) {
                readers.remove(view);
            }
        }
    }

    pub(super) fn lose(&mut self, relation: &str) {
        self.forget(relation);
        for view in self.readers.remove(relation).unwrap_or_default() {
            if let Some(reads) = self.reads.get_mut(&view) {
                reads.remove(relation);
            }
        }
    }

    pub(super) fn rename(&mut self, from: &str, to: &str) {
        let readers = self.readers.remove(from).unwrap_or_default();
        for view in &readers {
            if let Some(reads) = self.reads.get_mut(view) {
                let columns = reads.remove(from).unwrap_or_default();
                reads.insert(to.to_string(), columns);
            }
        }
        self.readers.insert(to.to_string(), readers);
    }

    pub(super) fn rename_column(&mut self, relation: &str, from: &str, to: &str) {
        for view in self.readers.get(relation).into_iter().flatten() {
            let reads = self.reads.get_mut(view);
            if let Some(columns) = reads.and_then(|reads| reads.get_mut(relation)) {
                if columns.remove(from) {
                    columns.insert(to.to_string());
                }
            }
        }
    }

    pub(super) fn readers<'a>(
        &'a self,
        relation: &'a str,
        column: Option<&'a str>,
    ) -> impl Iterator<Item = &'a str> {
        let readers = self.readers.get(relation).into_iter().flatten();
        readers.map(String::as_str).filter(move |view| {
            column.is_none_or(|column| {
                let reads = self.reads.get(*view).and_then(|reads| reads.get(relation));
                reads.is_some_and(|columns| columns.contains(column))
            })
        })
    }

    pub(super) fn all_readers(&self, relation: &str, column: Option<&str>) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut waiting: Vec<&str> = self.readers(relation, column).collect();
        while let Some(view) = waiting.pop() {
            if found.insert(view.to_string()) {
                waiting.extend(self.readers(view, None));
            }
        }
        found
    }
}
