use rustc_hash::FxHashMap;
use std::collections::VecDeque;

use super::state::{Loader, Rel};
use super::{by_name, BUILTIN_SCHEMAS};

pub(super) type Linked = FxHashMap<String, FxHashMap<String, String>>;

type Column<'a> = (&'a str, &'a str);

impl Loader {
    pub(super) fn linked_types(&self) -> Linked {
        let mut linked = Linked::default();
        if !self.overrides.names_columns() {
            return linked;
        }
        let keys = by_name(&self.relations)
            .into_iter()
            .filter_map(|(key, rel)| Some((key, rel.table()?)))
            .flat_map(|(key, table)| table.foreign_keys.iter().map(move |fk| (key, &fk.key)))
            .flat_map(|(key, fk)| {
                let columns = fk.columns.iter().map(move |column| (key, column.as_str()));
                let referred = fk.referred.iter().map(String::as_str);
                columns.zip(referred.map(|column| (fk.table.as_str(), column)))
            });
        let own = |(table, column): Column<'_>| self.overrides.own_entry(table, column);
        let mut nearest: VecDeque<(Column<'_>, &str)> = VecDeque::new();
        let mut referencing: FxHashMap<Column<'_>, Vec<Column<'_>>> = FxHashMap::default();
        for (column, referred) in keys {
            let columns = referencing.entry(referred).or_default();
            if columns.is_empty() {
                nearest.extend(own(referred).map(|python| (referred, python)));
            }
            columns.push(column);
        }
        while let Some((referred, python)) = nearest.pop_front() {
            for column in referencing.remove(&referred).unwrap_or_default() {
                if own(column).is_some() {
                    continue;
                }
                linked
                    .entry(column.0.to_string())
                    .or_default()
                    .entry(column.1.to_string())
                    .or_insert_with(|| {
                        nearest.push_back((column, python));
                        python.to_string()
                    });
            }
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
