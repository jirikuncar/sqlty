use rustc_hash::{FxHashMap, FxHashSet};
use std::collections::BTreeMap;

use super::state::{Loader, RawTable, Rel};
use super::{by_name, Entry, TypeOverrides, BUILTIN_SCHEMAS};

pub(super) type Linked = FxHashMap<String, FxHashMap<String, String>>;

type Column<'a> = (&'a str, &'a str);
type Table<'a> = (&'a str, &'a RawTable);
type Edges<'a> = FxHashMap<Column<'a>, Vec<Column<'a>>>;

struct Links<'a> {
    overrides: &'a TypeOverrides,
    referencing: Edges<'a>,
    linked: BTreeMap<Column<'a>, &'a str>,
}

impl<'a> Links<'a> {
    fn own(&self, (table, column): Column<'a>) -> Option<&'a Entry> {
        self.overrides.own_entry(table, column)
    }

    fn link(&mut self, column: Column<'a>, python: &'a str) -> bool {
        let free = !self.linked.contains_key(&column) && self.own(column).is_none();
        if free {
            self.linked.insert(column, python);
        }
        free
    }

    fn down(&mut self, mut nearest: Vec<(Column<'a>, &'a str)>) {
        while !nearest.is_empty() {
            let mut next = Vec::new();
            for (referred, python) in nearest {
                for column in self.referencing.remove(&referred).unwrap_or_default() {
                    if self.link(column, python) {
                        next.push((column, python));
                    }
                }
            }
            nearest = next;
        }
    }

    fn up(&mut self, from: Column<'a>, python: &'a str, references: &Edges<'a>) {
        let mut climbing = vec![from];
        while let Some(column) = climbing.pop() {
            for &referred in references.get(&column).into_iter().flatten() {
                if self.link(referred, python) {
                    self.down(vec![(referred, python)]);
                    climbing.push(referred);
                }
            }
        }
    }
}

fn identity<'a>((key, table): &Table<'a>) -> Option<Column<'a>> {
    let mut primary = table.columns.iter().filter(|column| column.primary_key);
    let first = primary.next()?;
    primary
        .next()
        .is_none()
        .then_some((key, first.name.as_str()))
}

fn foreign_keys<'a>(tables: &[Table<'a>]) -> Vec<(Column<'a>, Column<'a>)> {
    tables
        .iter()
        .flat_map(|(key, table)| table.foreign_keys.iter().map(move |fk| (*key, &fk.key)))
        .filter(|(_, fk)| !fk.table.is_empty())
        .flat_map(|(key, fk)| {
            let columns = fk.columns.iter().map(move |column| (key, column.as_str()));
            let referred = fk.referred.iter().map(String::as_str);
            columns.zip(referred.map(|column| (fk.table.as_str(), column)))
        })
        .collect()
}

fn references<'a>(tables: &[Table<'a>], keys: Vec<(Column<'a>, Column<'a>)>) -> Edges<'a> {
    let identities: FxHashSet<_> = tables.iter().filter_map(identity).collect();
    let mut references = Edges::default();
    for (column, referred) in keys {
        if !identities.contains(&column) {
            references.entry(column).or_default().push(referred);
        }
    }
    references
}

impl Loader {
    pub(super) fn linked_types(&self) -> Linked {
        if !self.overrides.names_columns() {
            return Linked::default();
        }
        let tables: Vec<Table<'_>> = by_name(&self.relations)
            .into_iter()
            .filter_map(|(key, rel)| Some((key, rel.table()?)))
            .collect();
        let keys = foreign_keys(&tables);
        let mut links = Links {
            overrides: &self.overrides,
            referencing: Edges::default(),
            linked: BTreeMap::new(),
        };
        let mut nearest = Vec::new();
        let mut mapped = Vec::new();
        for &(column, referred) in &keys {
            let columns = links.referencing.entry(referred).or_default();
            let first = columns.is_empty();
            columns.push(column);
            if first {
                nearest.extend(links.own(referred).map(|own| (referred, &*own.python)));
            }
            mapped.extend(
                links
                    .own(column)
                    .map(|own| (own.order, column, &*own.python)),
            );
        }
        links.down(nearest);
        if !mapped.is_empty() {
            let references = references(&tables, keys);
            mapped.sort_unstable();
            mapped.dedup();
            for (_, column, python) in mapped {
                links.up(column, python, &references);
            }
        }
        let mut linked = Linked::default();
        for ((table, column), python) in links.linked {
            let columns = linked.entry(table.to_string()).or_default();
            columns.insert(column.to_string(), python.to_string());
        }
        linked
    }

    pub(super) fn has_views(&self) -> bool {
        by_name(&self.relations).into_iter().any(|(key, rel)| {
            let schema = key.split_once('.').map_or("", |(schema, _)| schema);
            matches!(rel, Rel::View(_)) && !BUILTIN_SCHEMAS.contains(&schema)
        })
    }
}
