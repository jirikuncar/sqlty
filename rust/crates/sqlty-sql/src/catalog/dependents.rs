use std::collections::BTreeMap;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{AlterTableOperation, DropBehavior};

use crate::analyzer::SqlDialect;

use super::names::fold;
use super::state::{primary_key, Loader, RawForeignKey, RawTable, Rel};

#[derive(Clone, Default)]
pub(super) struct DroppedKeys(FxHashMap<String, Dropped>);

#[derive(Clone, Default)]
struct Dropped {
    table: u32,
    keys: FxHashMap<Vec<String>, u32>,
    columns: FxHashMap<String, u32>,
}

#[derive(Clone)]
pub(super) enum Loss {
    Table,
    Key(Vec<String>),
    Column(String),
}

#[derive(Default, PartialEq)]
pub(super) struct ChildRows {
    pub(super) nullable: FxHashSet<String>,
    pub(super) unkeyed: bool,
}

impl ChildRows {
    fn narrow(&mut self, parent: &RawTable) -> bool {
        let required = parent.columns.iter().filter(|c| c.not_null);
        let required: FxHashSet<&String> = required.map(|c| &c.name).collect();
        self.nullable.retain(|name| required.contains(name));
        self.unkeyed &= !parent.foreign_keys.is_empty();
        self.unkeyed || !self.nullable.is_empty()
    }
}

impl DroppedKeys {
    fn cut(&self, fk: &RawForeignKey) -> bool {
        let Some(dropped) = self.0.get(&fk.key.table) else {
            return false;
        };
        let mut referred = fk.key.referred.clone();
        referred.sort_unstable();
        let columns = referred.iter().filter_map(|c| dropped.columns.get(c));
        columns
            .chain(dropped.keys.get(&referred))
            .chain([&dropped.table])
            .any(|at| *at > fk.number)
    }
}

pub(super) fn losses_of(
    table: &RawTable,
    op: &AlterTableOperation,
    dialect: SqlDialect,
) -> Vec<Loss> {
    match op {
        AlterTableOperation::DropColumn { column_names, .. } => column_names
            .iter()
            .map(|name| Loss::Column(fold(name, dialect)))
            .collect(),
        AlterTableOperation::DropConstraint {
            name,
            drop_behavior: Some(DropBehavior::Cascade),
            ..
        } => dropped_constraint(table, &fold(name, dialect)),
        _ => Vec::new(),
    }
}

fn dropped_constraint(table: &RawTable, name: &str) -> Vec<Loss> {
    let keys = dropped_index(table, name);
    let checks = table.named_checks.iter().flat_map(|named| &named.checks);
    let known = !keys.is_empty()
        || table.not_null.iter().any(|c| c.name == name)
        || checks.into_iter().any(|check| *check.name == *name)
        || (table.foreign_keys.iter()).any(|fk| fk.name.as_deref() == Some(name));
    if known {
        return keys;
    }
    let unnamed = table.unique.iter().filter(|key| key.name.is_none());
    unnamed
        .map(|key| Loss::Key(key.columns.clone()))
        .chain([Loss::Key(primary_key(table))])
        .collect()
}

pub(super) fn dropped_index(table: &RawTable, name: &str) -> Vec<Loss> {
    let named = |own: &Option<String>| own.as_deref() == Some(name);
    let keys = table.unique.iter().filter(|key| named(&key.name));
    let indexes = table.indexes.iter().filter(|raw| named(&raw.name));
    keys.map(|key| key.columns.clone())
        .chain(indexes.map(|raw| raw.index.columns.iter().flatten().cloned().collect()))
        .map(Loss::Key)
        .collect()
}

impl Loader {
    pub(super) fn drop_keys(&mut self, table: &str, losses: Vec<Loss>) {
        if !self.postgres || losses.is_empty() {
            return;
        }
        self.numbered += 1;
        let at = self.numbered;
        let dropped = self.dropped_keys.0.entry(table.to_string()).or_default();
        for loss in losses {
            match loss {
                Loss::Table => dropped.table = at,
                Loss::Key(mut columns) => {
                    columns.sort_unstable();
                    dropped.keys.insert(columns, at);
                }
                Loss::Column(name) => {
                    dropped.columns.insert(name, at);
                }
            }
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
        let cut = |(key, table): (&String, &RawTable)| {
            let mut keys = table.foreign_keys.iter();
            keys.any(|fk| dropped.cut(fk)).then(|| key.clone())
        };
        let tables: Vec<String> = self.dependent_tables().filter_map(cut).collect();
        for key in tables {
            self.lose(&key);
            self.change_table(key, |table| {
                table.foreign_keys.retain(|fk| !dropped.cut(fk));
            });
        }
    }

    pub(super) fn read_children(&mut self) {
        if self.inherited.is_empty() {
            return;
        }
        for (parent, rows) in self.child_rows() {
            self.lose(&parent);
            self.change_table(parent, |table| table.child_rows = Some(Arc::new(rows)));
        }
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
