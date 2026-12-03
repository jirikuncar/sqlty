use std::sync::Arc;

#[cfg(test)]
use super::keys::visit;
use super::keys::{shape, split};
use super::{Catalog, ColumnNames, Columns, NameIndex, NameRef, ReferencedBy, RelationRef, Sorted};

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
}

#[derive(Clone, Copy, PartialEq)]
enum Visible {
    Only,
    Unqualified,
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::super::{load, visited};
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
