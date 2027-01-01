use std::cell::RefCell;
use std::ops::Deref;

use rustc_hash::FxHashMap;

use super::{Catalog, Overloads, Relation, SchemaColumn, TableRelation};
use crate::column::Column;

pub(crate) struct Lookup<'a> {
    catalog: &'a Catalog,
    found: RefCell<FxHashMap<Box<str>, Option<&'a Relation>>>,
    functions: RefCell<FxHashMap<Box<str>, FxHashMap<usize, Overloads<'a>>>>,
}

impl<'a> Lookup<'a> {
    pub(crate) fn new(catalog: &'a Catalog) -> Self {
        Self {
            catalog,
            found: RefCell::default(),
            functions: RefCell::default(),
        }
    }

    pub(crate) fn catalog(&self) -> &'a Catalog {
        self.catalog
    }

    pub(crate) fn type_override(&self, sql_type: &str) -> Option<&'a str> {
        self.catalog.overrides.for_type(sql_type)
    }

    fn find(&self, name: &str) -> Option<&'a Relation> {
        if let Some(&found) = self.found.borrow().get(name) {
            return found;
        }
        let found = self.catalog.find(name);
        self.found.borrow_mut().insert(name.into(), found);
        found
    }

    pub(crate) fn overloads(&self, name: &str, args: usize) -> Overloads<'a> {
        if self.catalog.functions.is_empty() {
            return Overloads::NONE;
        }
        let mut functions = self.functions.borrow_mut();
        if let Some(found) = functions.get(name).and_then(|counts| counts.get(&args)) {
            return *found;
        }
        let found = self.catalog.overloads(name, args);
        let counts = functions.entry(name.into()).or_default();
        counts.insert(args, found);
        found
    }

    pub(crate) fn source(&self, name: &str) -> Option<&'a super::Source> {
        self.catalog.source(name).map(|(_, source)| source)
    }

    fn table_relation(&self, name: &str) -> Option<&'a TableRelation> {
        match self.find(name)? {
            Relation::Table(table) => Some(table),
            _ => None,
        }
    }

    pub(crate) fn table(&self, name: &str) -> Option<&'a [SchemaColumn]> {
        self.table_relation(name)
            .map(|table| table.columns.as_slice())
    }

    pub(crate) fn column(&self, name: &str, column: &str) -> Option<Option<&'a SchemaColumn>> {
        #[cfg(test)]
        tests::COLUMNS.with(|count| count.set(count.get() + 1));
        match self.find(name)? {
            Relation::Table(table) => Some(table.column(column)),
            _ => None,
        }
    }

    pub(crate) fn nonnull_groups(&self, name: &str) -> &'a [Vec<String>] {
        let table = self.table_relation(name);
        table.map_or(&[], |table| &table.nonnull_groups)
    }

    pub(crate) fn checks(&self, name: &str) -> &'a [sqlparser::ast::Expr] {
        match self.find(name) {
            Some(Relation::Table(table)) => &table.checks,
            _ => &[],
        }
    }

    pub(crate) fn view(&self, name: &str) -> Option<&'a [Column]> {
        match self.find(name)? {
            Relation::View(columns) => Some(columns),
            _ => None,
        }
    }

    pub(crate) fn defines(&self, name: &str) -> bool {
        self.find(name).is_some()
    }

    pub(crate) fn is_unmodelled_system_relation(&self, name: &str) -> bool {
        self.find(name).is_none() && self.catalog.is_unmodelled_system_relation(name)
    }
}

impl Deref for Lookup<'_> {
    type Target = Catalog;

    fn deref(&self) -> &Catalog {
        self.catalog
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use std::cell::Cell;

    use crate::analyzer::{analyze_with_diagnostics, load_schema};
    use crate::catalog::visited;

    thread_local! {
        pub(super) static COLUMNS: Cell<usize> = const { Cell::new(0) };
    }

    #[test]
    fn an_analysis_finds_each_table_once_and_each_selected_column_twice() {
        let columns: Vec<String> = (0..64).map(|i| format!("c{i}")).collect();
        let schema = load_schema(
            &format!("CREATE TABLE t ({} INTEGER);", columns.join(" INTEGER, ")),
            "postgres",
        );
        let lookups = |n: usize| {
            let sql = format!("SELECT {} FROM t WHERE c0 = 1", columns[..n].join(", "));
            COLUMNS.with(|count| count.set(0));
            let tables = visited(|| {
                analyze_with_diagnostics(&sql, "postgres", Some(&schema));
            });
            (tables, COLUMNS.with(Cell::get))
        };
        let (one, _) = lookups(1);
        let (tables, half) = lookups(32);
        let (_, all) = lookups(64);
        assert_eq!(one, tables);
        assert_eq!(all - half, 2 * 32);
    }
}
