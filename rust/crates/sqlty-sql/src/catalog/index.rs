use std::sync::Arc;

use super::column_index::ColumnNames;
use super::joins::ReferencedBy;
use super::{Catalog, Relation, SchemaColumn};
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
    /// Relations whose name starts with `prefix`, at most `limit`, by name. With a
    /// `schema` (PostgreSQL only), those of that schema; without, those a bare name finds:
    /// `pg_catalog`, then the `search_path`, the first schema defining a name hiding the
    /// others. `"Us` keeps its case in PostgreSQL; an unquoted prefix folds to lower case.
    ///
    /// O(log N + k), where k counts the entries walked: the matches, and in the
    /// unqualified case the same names in schemas a bare name does not reach.
    pub fn relations_with_prefix(
        &self,
        prefix: &str,
        schema: Option<&str>,
        limit: usize,
    ) -> Vec<RelationRef<'_>> {
        self.with_prefix(&self.index.relations, prefix, schema, limit)
            .map(|name| self.relation_ref(name.key))
            .collect()
    }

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

    /// The relations a bare name starting with `prefix` finds, those of the `search_path`
    /// schemas first, in path order, then `pg_catalog`'s: what completion offers, the
    /// schema's own tables before the system catalogs. At most `limit`. O(p × (log N + k))
    /// for p schemas on the path.
    pub fn visible_relations_with_prefix(
        &self,
        prefix: &str,
        limit: usize,
    ) -> Vec<RelationRef<'_>> {
        let prefix = self.fold_typed(prefix);
        let sorted = &self.index.relations;
        let mut schemas: Vec<&str> = self.search_path.iter().map(String::as_str).collect();
        schemas.retain(|schema| *schema != "pg_catalog");
        schemas.push("pg_catalog");
        let mut keys = Vec::new();
        for (i, schema) in schemas.iter().enumerate() {
            if schemas[..i].contains(schema) || keys.len() == limit {
                continue;
            }
            keys.extend(sorted.matching(
                &prefix,
                Some(schema),
                &self.search_path,
                Visible::Only,
                limit - keys.len(),
            ));
        }
        keys.into_iter().map(|key| self.relation_ref(key)).collect()
    }

    /// Functions whose name starts with `prefix`, those of unknown shape included; see
    /// [`Catalog::relations_with_prefix`].
    pub fn functions_with_prefix(
        &self,
        prefix: &str,
        schema: Option<&str>,
        limit: usize,
    ) -> Vec<NameRef<'_>> {
        self.with_prefix(&self.index.functions, prefix, schema, limit)
            .collect()
    }

    /// The columns of the table or view `name` (a [`NameRef::key`], or a name as a query
    /// writes it); `None` for an unknown name or a relation of unknown shape. O(1).
    pub fn columns_of(&self, name: &str) -> Option<Columns<'_>> {
        shape(self.find(name)?)
    }

    fn with_prefix<'a>(
        &'a self,
        sorted: &'a Sorted,
        prefix: &str,
        schema: Option<&str>,
        limit: usize,
    ) -> impl Iterator<Item = NameRef<'a>> {
        let prefix = self.fold_typed(prefix);
        let schema = schema
            .filter(|_| self.postgres)
            .map(|schema| self.fold_typed(schema));
        sorted
            .matching(
                &prefix,
                schema.as_deref(),
                &self.search_path,
                Visible::Unqualified,
                limit,
            )
            .into_iter()
            .map(|key| self.name_ref(key))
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

#[derive(Clone, Default)]
pub(super) struct NameIndex {
    pub(super) relations: Sorted,
    pub(super) columns: ColumnNames,
    functions: Sorted,
    pub(super) referenced_by: ReferencedBy,
}

impl NameIndex {
    pub(super) fn new(catalog: &Catalog) -> Self {
        let relations = Sorted::new(catalog.relations.keys());
        NameIndex {
            columns: ColumnNames::new(catalog, &relations.by_key),
            relations,
            functions: Sorted::new(
                catalog
                    .functions
                    .keys()
                    .chain(catalog.unknown_functions.keys()),
            ),
            referenced_by: ReferencedBy::new(catalog),
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Sorted {
    pub(super) by_key: Vec<Arc<str>>,
    by_name: Vec<Arc<str>>,
}

impl Sorted {
    fn new<'a>(keys: impl Iterator<Item = &'a Arc<str>>) -> Self {
        let mut by_key: Vec<Arc<str>> = keys.cloned().collect();
        by_key.sort_unstable_by(|a, b| split(a).cmp(&split(b)));
        by_key.dedup();
        let mut by_name = by_key.clone();
        by_name.sort_unstable_by(|a, b| split(a).1.cmp(split(b).1).then_with(|| a.cmp(b)));
        Sorted { by_key, by_name }
    }

    #[expect(clippy::too_many_arguments, reason = "split it, never grow it")]
    fn matching(
        &self,
        prefix: &str,
        schema: Option<&str>,
        path: &[String],
        visible: Visible,
        limit: usize,
    ) -> Vec<&str> {
        let (sorted, start) = match schema {
            Some(schema) => (
                &self.by_key,
                self.by_key
                    .partition_point(|key| split(key) < (schema, prefix)),
            ),
            None => (
                &self.by_name,
                self.by_name.partition_point(|key| split(key).1 < prefix),
            ),
        };
        let mut found = Vec::new();
        for key in &sorted[start..] {
            if found.len() == limit {
                break;
            }
            #[cfg(test)]
            visit();
            let (key_schema, name) = split(key);
            if !name.starts_with(prefix) || schema.is_some_and(|schema| schema != key_schema) {
                break;
            }
            let checked = visible == Visible::Only || schema.is_none();
            if !checked || self.visible(key_schema, name, path) {
                found.push(&**key);
            }
        }
        found
    }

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

#[derive(Clone, Copy, PartialEq)]
enum Visible {
    Only,
    Unqualified,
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

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::super::load;
    use super::*;

    fn pg(sql: &str) -> Catalog {
        load(sql, "postgres").0
    }

    #[test]
    fn index_shares_the_catalog_keys() {
        let mut sql = String::new();
        for i in 0..5000 {
            sql += &format!("CREATE TABLE t{i} (id int);\n");
        }
        let c = pg(&sql);
        let sorted = &c.index.relations;
        assert_eq!(sorted.by_key.len(), c.relations.len());
        assert_eq!(sorted.by_name.len(), c.relations.len());
        for key in c.relations.keys() {
            let sources = usize::from(c.sources.contains_key(key));
            assert_eq!(Arc::strong_count(key), 3 + sources, "{key}");
        }
        let pointers =
            (sorted.by_key.capacity() + sorted.by_name.capacity()) * size_of::<Arc<str>>();
        assert!(pointers <= 2 * 2 * c.relations.len() * size_of::<Arc<str>>());
    }

    #[test]
    fn lookups_do_not_depend_on_the_number_of_tables() {
        let counts: Vec<_> = [50, 540, 5000]
            .into_iter()
            .map(|tables| {
                let mut sql = String::from("CREATE TABLE other.users (id int);\n");
                for i in 0..tables {
                    sql += &format!(
                        "CREATE TABLE t{i} (id int);\nCREATE TABLE other.t{i} (id int);\n"
                    );
                }
                sql += "CREATE TABLE users (id int);\n";
                let c = pg(&sql);
                let user =
                    visited(|| assert_eq!(c.relations_with_prefix("user", None, 10).len(), 1));
                let capped =
                    visited(|| assert_eq!(c.relations_with_prefix("t1", None, 5).len(), 5));
                let qualified = visited(|| {
                    assert_eq!(c.relations_with_prefix("t1", Some("other"), 5).len(), 5);
                });
                let none = visited(|| assert!(c.relations_with_prefix("zz", None, 10).is_empty()));
                let path_first =
                    visited(|| assert_eq!(c.visible_relations_with_prefix("t1", 5).len(), 5));
                let column = visited(|| assert_eq!(c.columns_with_prefix("i", 5).len(), 5));
                (user, capped, qualified, none, path_first, column)
            })
            .collect();
        assert_eq!(counts[0], counts[1]);
        assert_eq!(counts[1], counts[2]);
        assert!(
            counts[2].0 <= 3 && counts[2].1 <= 10 && counts[2].2 <= 5 && counts[2].5 <= 5,
            "{counts:?}"
        );
    }
}
