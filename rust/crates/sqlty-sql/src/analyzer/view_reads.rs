use std::collections::BTreeMap;

use sqlparser::ast::{CreateView, JoinConstraint, TableFactor, TableWithJoins};

use super::context::Analyzer;
use super::merged_star::using_names;
use super::resolve::{ColumnRef, Resolved};
use super::sources::{any_merging_join, join_constraint, relation_name, Scope, Source};
use super::{SchemaData, SqlDialect};
use crate::diagnostics::Diagnostics;

type ColumnRead = (String, String);
type Joined = BTreeMap<String, Vec<Option<ColumnRead>>>;

pub(crate) fn view_reads(
    catalog: &SchemaData,
    dialect: SqlDialect,
    view: &CreateView,
) -> Vec<ColumnRead> {
    let analyzer = Analyzer {
        diag: Diagnostics::reading(),
        ..Analyzer::new(catalog, dialect)
    };
    let _ = analyzer.query_columns(&view.query, None);
    analyzer.diag.reads()
}

impl Analyzer<'_> {
    pub(super) fn read_reference(&self, resolved: &Resolved<'_, '_>, scope: &Scope) {
        let stored = matches!(
            resolved.found,
            ColumnRef::Schema(_) | ColumnRef::Virtual { local: false, .. }
        );
        let certain = resolved.parts.len() > 1 || scope.iter().all(|s| self.reads_columns(s));
        if stored && certain {
            self.diag.read(&resolved.table, &resolved.column);
        }
    }

    pub(super) fn read_star(&self, reference: Option<&str>, scope: &Scope) {
        if !self.diag.reads_wanted() {
            return;
        }
        for source in scope.star_sources(reference) {
            for (table, column) in self.columns_read(&source).into_iter().filter_map(|c| c.1) {
                self.diag.read(&table, &column);
            }
        }
    }

    pub(super) fn read_merged(&self, from: &[TableWithJoins], scope: &Scope) {
        if !self.diag.reads_wanted() || !any_merging_join(from) {
            return;
        }
        for table in from {
            self.read_joined(table, scope);
        }
    }

    fn read_joined(&self, table: &TableWithJoins, scope: &Scope) -> Joined {
        let mut left = self.factor_reads(&table.relation, scope);
        for join in &table.joins {
            let right = self.factor_reads(&join.relation, scope);
            let shared = match join_constraint(join) {
                Some(JoinConstraint::Using(names)) => {
                    using_names(names, self.dialect).unwrap_or_default()
                }
                Some(JoinConstraint::Natural) => {
                    let common = right.keys().filter(|name| left.contains_key(*name));
                    common.cloned().collect()
                }
                _ => Vec::new(),
            };
            for name in &shared {
                let sides = [left.remove(name), right.get(name).cloned()];
                for (table, column) in sides.iter().flatten().flatten().flatten() {
                    self.diag.read(table, column);
                }
            }
            for (name, columns) in right {
                left.entry(name).or_default().extend(columns);
            }
        }
        left
    }

    fn factor_reads(&self, factor: &TableFactor, scope: &Scope) -> Joined {
        if let TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } = factor
        {
            return self.read_joined(table_with_joins, scope);
        }
        let source = relation_name(factor).and_then(|name| scope.find(&name));
        let mut columns = Joined::default();
        for (name, column) in source.into_iter().flat_map(|s| self.columns_read(s)) {
            columns.entry(name).or_default().push(column);
        }
        columns
    }

    fn columns_read(&self, source: &Source) -> Vec<(String, Option<ColumnRead>)> {
        let Some(table) = source.table.named() else {
            return Vec::new();
        };
        let names: Vec<String> = match (self.virtual_columns(table), self.schema.table(table)) {
            (Some(view), _) => view.iter().map(|column| column.name.clone()).collect(),
            (None, Some(table)) => table.iter().map(|column| column.name.clone()).collect(),
            (None, None) => Vec::new(),
        };
        let mut shown = names.clone();
        let renames = source.renames.iter().flat_map(|renames| renames.iter());
        for (rename, name) in renames.zip(&mut shown) {
            name.clone_from(&rename.alias);
        }
        let stored = !self.virtuals.contains_key(table);
        let read = |name| stored.then(|| (table.to_string(), name));
        shown.into_iter().zip(names.into_iter().map(read)).collect()
    }
}
