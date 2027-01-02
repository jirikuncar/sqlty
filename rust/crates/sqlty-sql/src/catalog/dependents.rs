use std::collections::BTreeMap;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{AlterTableOperation, DropBehavior};

use crate::analyzer::SqlDialect;

use super::alter::forget_every_check;
use super::names::fold;
use super::state::{primary_key, Loader, RawForeignKey, RawTable, RawUnique, Rel};

#[derive(Clone, Default)]
pub(super) struct DroppedKeys(FxHashMap<String, Dropped>);

#[derive(Clone, Default)]
struct Dropped {
    every_key: u32,
    keys: FxHashMap<Vec<String>, u32>,
    columns: Vec<(u32, Arc<[String]>)>,
}

struct Cut<'a> {
    dropped: &'a Dropped,
    columns: FxHashMap<&'a str, u32>,
}

#[derive(Clone)]
pub(super) enum LostKeys {
    Every,
    Of(Vec<Vec<String>>),
}

#[derive(Default, PartialEq)]
pub(super) struct ChildRows {
    pub(super) nullable: FxHashSet<String>,
    pub(super) unkeyed: bool,
    unchecked: bool,
}

impl ChildRows {
    fn narrow(&mut self, parent: &RawTable) -> bool {
        let required = parent.columns.iter().filter(|c| c.not_null);
        let required: FxHashSet<&String> = required.map(|c| &c.name).collect();
        self.nullable.retain(|name| required.contains(name));
        self.unchecked = self.unkeyed && parent.own_checks;
        self.unkeyed &= !parent.foreign_keys.is_empty();
        self.unkeyed || self.unchecked || !self.nullable.is_empty()
    }
}

impl<'a> Cut<'a> {
    fn new(dropped: &'a Dropped) -> Self {
        let lost = dropped.columns.iter();
        let columns = lost.flat_map(|(at, names)| names.iter().map(|name| (name.as_str(), *at)));
        Cut {
            dropped,
            columns: columns.collect(),
        }
    }

    fn cuts(&self, fk: &RawForeignKey) -> bool {
        let mut referred = fk.key.referred.clone();
        referred.sort_unstable();
        let columns = referred.iter().filter_map(|c| self.columns.get(c.as_str()));
        columns
            .chain(self.dropped.keys.get(&referred))
            .chain([&self.dropped.every_key])
            .any(|at| *at > fk.number)
    }
}

pub(super) fn lost_columns(
    table: &RawTable,
    op: &AlterTableOperation,
    dialect: SqlDialect,
) -> Vec<String> {
    let names = match op {
        AlterTableOperation::DropColumn { column_names, .. } => column_names.as_slice(),
        AlterTableOperation::RenameColumn {
            old_column_name, ..
        } => std::slice::from_ref(old_column_name),
        _ => &[],
    };
    let names = names.iter().map(|name| fold(name, dialect));
    names.filter(|name| table.has_column(name)).collect()
}

pub(super) fn gone_from(old: &RawTable, new: &RawTable, lost: &Arc<[String]>) -> Arc<[String]> {
    let number = |table: &RawTable, name: &String| {
        let column = table.columns.iter().find(|c| c.name == *name);
        column.map(|c| c.number)
    };
    let kept = |name: &String| number(new, name).is_some_and(|n| number(old, name) == Some(n));
    match lost.iter().any(kept) {
        true => lost.iter().filter(|name| !kept(name)).cloned().collect(),
        false => Arc::clone(lost),
    }
}

pub(super) fn lost_keys(
    table: &RawTable,
    bare: &str,
    op: &AlterTableOperation,
    dialect: SqlDialect,
) -> LostKeys {
    let AlterTableOperation::DropConstraint {
        name,
        drop_behavior: Some(DropBehavior::Cascade),
        ..
    } = op
    else {
        return LostKeys::Of(Vec::new());
    };
    let name = fold(name, dialect);
    if name == format!("{bare}_pkey") {
        return LostKeys::Of(vec![primary_key(table)]);
    }
    let named = |key: &&RawUnique| match &key.name {
        Some(own) => *own == name,
        None => name == format!("{bare}_{}_key", key.columns.join("_")),
    };
    let keys: Vec<_> = (table.unique.iter().filter(named))
        .map(|key| key.columns.clone())
        .collect();
    let mut checks = table.named_checks.iter().flat_map(|named| &named.checks);
    let known = !keys.is_empty()
        || table.not_null.iter().any(|c| c.name == name)
        || checks.any(|check| *check.name == *name)
        || table.foreign_keys.iter().any(|fk| fk.is_named(&name, bare));
    match known {
        true => LostKeys::Of(keys),
        false => LostKeys::Every,
    }
}

pub(super) fn dropped_index(table: &RawTable, name: &str) -> LostKeys {
    let keys = table.unique.iter();
    let keys = keys.filter(|key| key.name.as_deref() == Some(name));
    LostKeys::Of(keys.map(|key| key.columns.clone()).collect())
}

impl Loader {
    pub(super) fn stamp(&mut self) -> u32 {
        self.numbered += 1;
        self.numbered
    }

    pub(super) fn lose_keys(&mut self, at: u32, table: &str, lost: &LostKeys) {
        if !self.postgres || matches!(lost, LostKeys::Of(keys) if keys.is_empty()) {
            return;
        }
        let dropped = self.dropped_keys.0.entry(table.to_string()).or_default();
        match lost {
            LostKeys::Every => dropped.every_key = at,
            LostKeys::Of(keys) => {
                for mut columns in keys.iter().cloned() {
                    columns.sort_unstable();
                    dropped.keys.insert(columns, at);
                }
            }
        }
    }

    pub(super) fn lose_columns(&mut self, at: u32, table: &str, lost: &Arc<[String]>) {
        if self.postgres && !lost.is_empty() {
            let dropped = self.dropped_keys.0.entry(table.to_string()).or_default();
            dropped.columns.push((at, Arc::clone(lost)));
        }
    }

    pub(super) fn dropped_in_children<'a>(
        &self,
        key: &str,
        columns: &'a [String],
    ) -> FxHashMap<String, FxHashSet<&'a str>> {
        let table = |key: &str| self.relations.get(key).and_then(Rel::table);
        let mut dropped: FxHashMap<String, FxHashSet<&str>> = FxHashMap::default();
        for name in columns {
            let mut holders: FxHashMap<&str, usize> = FxHashMap::default();
            let mut queue = vec![key];
            while let Some(parent) = queue.pop() {
                for child in self.children.get(parent).into_iter().flatten() {
                    let Some(known) = table(child).filter(|table| table.inherits_column(name))
                    else {
                        continue;
                    };
                    let left = holders.entry(child).or_insert_with(|| {
                        let parents = known.parents.iter().filter_map(|parent| table(parent));
                        parents.filter(|parent| parent.has_column(name)).count()
                    });
                    *left = left.saturating_sub(1);
                    if *left == 0 {
                        dropped.entry(child.clone()).or_default().insert(name);
                        queue.push(child);
                    }
                }
            }
        }
        dropped
    }

    pub(super) fn own_columns(&self, table: &mut RawTable) {
        let parents = table.parents.iter();
        let parents = parents.filter_map(|parent| self.relations.get(parent)?.table());
        let held = parents.flat_map(|parent| parent.columns.iter().map(|c| c.name.as_str()));
        let held: FxHashSet<&str> = held.collect();
        for column in &mut table.columns {
            column.inherited &= held.contains(column.name.as_str());
        }
    }

    pub(super) fn drop_table(&mut self, key: &str) {
        let at = self.stamp();
        for key in std::iter::once(key.to_string()).chain(self.descendants(key)) {
            self.lose_keys(at, &key, &LostKeys::Every);
            self.set_relation(key, None);
        }
    }

    fn dependent_tables(&self) -> impl Iterator<Item = (&String, &RawTable)> {
        let found = |key| Some((key, self.relations.get(key)?.table()?));
        self.dependents.iter().filter_map(found)
    }

    pub(super) fn cut_foreign_keys(&mut self) {
        let dropped = std::mem::take(&mut self.dropped_keys);
        if dropped.0.is_empty() {
            return;
        }
        let mut cuts: FxHashMap<&str, Cut<'_>> = FxHashMap::default();
        let mut cut = |fk: &&RawForeignKey| {
            let found = dropped.0.get_key_value(&fk.key.table);
            found.is_some_and(|(table, lost)| {
                let cut = cuts.entry(table).or_insert_with(|| Cut::new(lost));
                cut.cuts(fk)
            })
        };
        let mut changed = Vec::new();
        for (key, table) in self.dependent_tables() {
            let keys = table.foreign_keys.iter();
            let kept: Vec<_> = keys.filter(|fk| !cut(fk)).cloned().collect();
            if kept.len() < table.foreign_keys.len() {
                changed.push((key.clone(), kept));
            }
        }
        for (key, kept) in changed {
            self.lose(&key);
            self.change_table(key, |table| table.foreign_keys = kept);
        }
    }

    pub(super) fn read_children(&mut self) {
        if self.children.is_empty() {
            return;
        }
        let mut values = Some(FxHashSet::default());
        for (parent, rows) in self.child_rows() {
            self.lose(&parent);
            let old = self.relations.get(&parent).and_then(Rel::table).cloned();
            let own_checks = rows.unchecked;
            self.change_table(parent.clone(), |table| {
                table.child_rows = Some(Arc::new(rows));
                if own_checks {
                    forget_every_check(table);
                }
            });
            let new = self.relations.get(&parent).and_then(Rel::table).cloned();
            for (old, new) in old.iter().zip(&new).filter(|_| own_checks) {
                self.note_losses(&parent, (old, new), false, &mut values);
            }
        }
        self.forget_view_values(values.as_ref());
    }

    fn child_rows(&self) -> BTreeMap<String, ChildRows> {
        let mut found: BTreeMap<String, ChildRows> = BTreeMap::new();
        let mut open = Vec::new();
        for (key, table) in self
            .dependent_tables()
            .filter(|(_, t)| !t.parents.is_empty())
        {
            let nullable = table.columns.iter().filter(|c| !c.not_null);
            open.extend(nullable.map(|column| (key, &column.name)));
            for parent in table.parents.iter().filter(|_| !table.partition) {
                found.entry(parent.clone()).or_default().unkeyed = true;
            }
        }
        while let Some((child, column)) = open.pop() {
            let table = self.relations.get(child).and_then(Rel::table);
            for parent in table.iter().flat_map(|table| &table.parents) {
                let rows = found.entry(parent.clone()).or_default();
                if rows.nullable.insert(column.clone()) {
                    open.push((parent, column));
                }
            }
        }
        found.retain(|parent, rows| {
            let table = self.relations.get(parent).and_then(Rel::table);
            table.is_some_and(|table| rows.narrow(table))
        });
        found
    }
}
