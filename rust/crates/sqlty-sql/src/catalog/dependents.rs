use std::collections::{BTreeMap, BTreeSet};

use rustc_hash::FxHashMap;
use sqlparser::ast::{AlterTableOperation, DropBehavior};

use super::names::fold;
use super::state::Loader;

pub(super) type Reads = BTreeMap<String, BTreeSet<String>>;

#[derive(Clone, Default)]
pub(super) struct Dependents {
    reads: FxHashMap<String, Reads>,
    readers: FxHashMap<String, BTreeSet<String>>,
    pub(super) referrers: FxHashMap<String, BTreeSet<String>>,
    pub(super) typed: FxHashMap<String, BTreeSet<String>>,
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
            self.readers.entry(relation).or_default().remove(view);
        }
    }

    pub(super) fn lose(&mut self, relation: &str) {
        self.forget(relation);
        self.referrers.remove(relation);
        for view in self.readers.remove(relation).unwrap_or_default() {
            self.reads.entry(view).or_default().remove(relation);
        }
    }

    pub(super) fn rename(&mut self, from: &str, to: &str) {
        let readers = self.readers.remove(from).unwrap_or_default();
        for view in &readers {
            let reads = self.reads.entry(view.clone()).or_default();
            let columns = reads.remove(from).unwrap_or_default();
            reads.insert(to.to_string(), columns);
        }
        self.readers.insert(to.to_string(), readers);
    }

    pub(super) fn rename_column(&mut self, relation: &str, from: &str, to: &str) {
        for view in self.readers.get(relation).into_iter().flatten() {
            let reads = self.reads.entry(view.clone()).or_default();
            let columns = reads.entry(relation.to_string()).or_default();
            if columns.remove(from) {
                columns.insert(to.to_string());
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
        self.some_readers(relation, column, usize::MAX)
    }

    pub(super) fn some_readers(
        &self,
        relation: &str,
        column: Option<&str>,
        most: usize,
    ) -> BTreeSet<String> {
        let mut found = BTreeSet::new();
        let mut waiting: Vec<&str> = self.readers(relation, column).take(most).collect();
        while let Some(view) = waiting.pop().filter(|_| found.len() < most) {
            if found.insert(view.to_string()) {
                waiting.extend(self.readers(view, None).take(most));
            }
        }
        found
    }
}

impl Loader {
    pub(super) fn drop_relation(&mut self, key: String, cascade: bool) {
        if cascade {
            self.drop_readers(&key, None);
        }
        self.set_relation(key, None);
    }

    pub(super) fn drop_readers(&mut self, key: &str, column: Option<&str>) {
        let dependents = self.dependents.iter();
        let readers: Vec<String> = dependents
            .flat_map(|dependents| dependents.all_readers(key, column))
            .collect();
        for view in readers {
            self.set_relation(view, None);
        }
    }

    pub(super) fn drop_referrers(&mut self, key: &str, drops: impl Fn(&[String]) -> bool) {
        for owner in self.referrers(key) {
            self.change_table(owner, |table| {
                table
                    .foreign_keys
                    .retain(|fk| fk.key.table != key || !drops(&fk.key.referred));
            });
        }
    }

    pub(super) fn follow_columns(
        &mut self,
        key: &str,
        tables: &[String],
        ops: &[AlterTableOperation],
    ) {
        for op in ops {
            match op {
                AlterTableOperation::RenameColumn {
                    old_column_name,
                    new_column_name,
                } => {
                    let old = fold(old_column_name, self.dialect);
                    let new = fold(new_column_name, self.dialect);
                    self.follow_column(key, tables, &old, &new);
                }
                AlterTableOperation::DropColumn {
                    column_names,
                    drop_behavior: Some(DropBehavior::Cascade),
                    ..
                } => {
                    for column in column_names {
                        let column = fold(column, self.dialect);
                        self.drop_readers(key, Some(&column));
                        self.drop_referrers(key, |referred| referred.contains(&column));
                    }
                }
                _ => {}
            }
        }
    }

    fn follow_column(&mut self, key: &str, tables: &[String], old: &str, new: &str) {
        let Some(dependents) = &mut self.dependents else {
            return;
        };
        for table in tables {
            dependents.rename_column(table, old, new);
        }
        for owner in self.referrers(key) {
            self.change_table(owner, |table| {
                let keys = table.foreign_keys.iter_mut().map(|fk| &mut fk.key);
                let referred = keys.filter(|fk| fk.table == key).map(|fk| &mut fk.referred);
                for column in referred.flatten().filter(|column| *column == old) {
                    *column = new.to_string();
                }
            });
        }
    }

    pub(super) fn follow_relation(&mut self, from: &str, to: &str) {
        let Some(dependents) = &mut self.dependents else {
            return;
        };
        dependents.rename(from, to);
        let referrers = dependents.referrers.remove(from).unwrap_or_default();
        let referrers: BTreeSet<String> = referrers
            .into_iter()
            .map(|owner| if owner == from { to.to_string() } else { owner })
            .collect();
        dependents
            .referrers
            .insert(to.to_string(), referrers.clone());
        for owner in referrers {
            self.change_table(owner, |table| {
                let keys = table.foreign_keys.iter_mut().map(|fk| &mut fk.key);
                for fk in keys.filter(|fk| fk.table == from) {
                    fk.table = to.to_string();
                }
            });
        }
    }

    fn referrers(&self, key: &str) -> Vec<String> {
        let referrers = self
            .dependents
            .iter()
            .filter_map(|dependents| dependents.referrers.get(key));
        referrers.flatten().cloned().collect()
    }
}
