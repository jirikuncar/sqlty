use super::{Catalog, Relation, SchemaColumn, Sorted};
use crate::column::Column;

#[cfg(test)]
thread_local! {
    static VISITED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
pub(super) fn visit() {
    VISITED.with(|count| count.set(count.get() + 1));
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
pub(crate) fn visited(run: impl FnOnce()) -> usize {
    VISITED.with(|count| count.set(0));
    run();
    VISITED.with(std::cell::Cell::get)
}

/// A name the catalog defines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct NameRef<'a> {
    /// The catalog key, `schema.name`, which [`Catalog::columns_of`] takes.
    pub key: &'a str,
    /// The schema; `None` outside PostgreSQL, where names have none.
    pub schema: Option<&'a str>,
    /// The name, folded as the catalog folds it.
    pub name: &'a str,
}

/// What a relation is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RelationKind {
    /// A table, with known columns.
    Table,
    /// A view, with known columns.
    View,
    /// Defined, but its shape is not known.
    Unknown,
}

/// A relation the catalog defines.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RelationRef<'a> {
    /// Its name.
    pub name: NameRef<'a>,
    /// Table, view, or unknown shape.
    pub kind: RelationKind,
}

/// The columns of a relation, as the catalog stores them.
#[derive(Clone, Copy, Debug)]
pub enum Columns<'a> {
    /// A table's columns.
    Table(&'a [SchemaColumn]),
    /// A view's output columns.
    View(&'a [Column]),
}

impl Catalog {
    pub(super) fn relation_ref<'a>(&'a self, key: &'a str) -> RelationRef<'a> {
        RelationRef {
            kind: match self.relations[key] {
                Relation::Table(_) => RelationKind::Table,
                Relation::View(_) => RelationKind::View,
                Relation::Unknown => RelationKind::Unknown,
            },
            name: self.name_ref(key),
        }
    }

    pub(super) fn name_ref<'a>(&self, key: &'a str) -> NameRef<'a> {
        let (schema, name) = split(key);
        NameRef {
            key,
            schema: self.postgres.then_some(schema),
            name,
        }
    }

    pub(crate) fn fold_typed(&self, text: &str) -> String {
        if !self.postgres {
            return text
                .trim_start_matches(['"', '`', '['])
                .trim_end_matches(['"', '`', ']'])
                .to_lowercase();
        }
        match text.strip_prefix('"') {
            Some(quoted) => quoted.strip_suffix('"').unwrap_or(quoted).to_string(),
            None => text.to_lowercase(),
        }
    }
}

impl Sorted {
    pub(super) fn visible(&self, schema: &str, name: &str, path: &[String]) -> bool {
        std::iter::once("pg_catalog")
            .chain(path.iter().map(String::as_str))
            .find(|on_path| *on_path == schema || self.contains(on_path, name))
            == Some(schema)
    }

    fn contains(&self, schema: &str, name: &str) -> bool {
        self.by_key
            .binary_search_by(|key| split(key).cmp(&(schema, name)))
            .is_ok()
    }
}

pub(super) fn shape(relation: &Relation) -> Option<Columns<'_>> {
    match relation {
        Relation::Table(table) => Some(Columns::Table(&table.columns)),
        Relation::View(columns) => Some(Columns::View(columns)),
        Relation::Unknown => None,
    }
}

pub(super) fn split(key: &str) -> (&str, &str) {
    key.split_once('.').unwrap_or(("", key))
}
