use std::rc::Rc;

use sqlparser::ast::{ObjectName, TableFactor, TableWithJoins};

use crate::catalog::FunctionReturn;
use crate::column::MAX_COLUMNS;

use super::context::{Analyzer, Barred};
use super::dialect::SqlDialect;
use super::names::{object_name, table_key};
use super::sources::{any_merging_join, derived_table, relation_name, relations, Scope, Source};
use super::typed::Typed;
use super::SchemaColumn;
use crate::column::{Column, Nullability};

impl<'a> Analyzer<'a> {
    pub(super) fn function_rows(&self, name: &ObjectName, args: usize) -> Option<Vec<Column>> {
        let column =
            |name: String, typed: Typed| Column::from_typed(name, typed, Nullability::Unknown);
        Some(
            match self.schema.function(&table_key(name, self.dialect), args)? {
                FunctionReturn::Rows(columns) | FunctionReturn::Row(_, columns) => columns
                    .iter()
                    .map(|col| {
                        Column::from_typed(
                            col.name.clone(),
                            col.typed(self.dialect),
                            Nullability::declared(col.not_null),
                        )
                    })
                    .collect(),
                FunctionReturn::Scalar(typed) | FunctionReturn::SetOf(typed) => {
                    vec![column(object_name(name), typed.clone().into())]
                }
            },
        )
    }

    pub(super) fn is_virtual(&self, name: &ObjectName) -> bool {
        let table = table_key(name, self.dialect);
        if name.0.len() == 1 {
            self.virtual_columns(&table).is_some()
        } else {
            self.schema.view(&table).is_some()
        }
    }

    pub(super) fn is_system_catalog(&self, name: &ObjectName) -> bool {
        self.schema
            .is_unmodelled_system_relation(&table_key(name, self.dialect))
    }

    pub(super) fn correlated(&self, scope: &Scope) -> Analyzer<'a> {
        let mut inner = self.clone();
        inner.outer = scope.with_outer(&self.outer);
        if let Some(clause) = inner.barring.take() {
            inner.barred = Some(Rc::new(Barred {
                parent: inner.barred,
                sources: self.outer.len()..inner.outer.len(),
                clause,
            }));
        } else if self.dialect == SqlDialect::Sqlite {
            inner.barred = None;
        }
        inner
    }

    pub(super) fn outer_star(&self, reference: &str, scope: &Scope) -> Option<&Scope> {
        let reference = reference.to_lowercase();
        let outer = matches!(self.dialect, SqlDialect::Postgres(_))
            && !scope.reads(&reference)
            && self.outer.reads(&reference);
        outer.then_some(&*self.outer)
    }

    pub(super) fn star_resolvable(&self, from: &[TableWithJoins], reference: Option<&str>) -> bool {
        if reference.is_none() && any_merging_join(from) {
            return false;
        }
        let reference = reference.map(str::to_lowercase);
        let mut matched = relations(from)
            .filter(|factor| reference.is_none() || relation_name(factor) == reference)
            .peekable();
        matched.peek().is_some()
            && matched.all(|factor| match factor {
                TableFactor::Table { name, .. } => self
                    .virtual_columns(&table_key(name, self.dialect))
                    .is_none_or(|columns| !columns.iter().any(Column::is_unknown_star)),
                TableFactor::Derived { .. } => self
                    .virtuals
                    .get(&derived_table(factor))
                    .is_some_and(|columns| !columns.iter().any(Column::is_unknown_star)),
                TableFactor::UNNEST { .. }
                | TableFactor::Function { .. }
                | TableFactor::JsonTable { .. }
                | TableFactor::XmlTable { .. } => relation_name(factor)
                    .is_some_and(|name| self.virtuals.contains_key(&format!("({name})"))),
                _ => false,
            })
    }

    pub(super) fn star_columns(
        &self,
        reference: Option<&str>,
        scope: &Scope,
    ) -> Option<Vec<Column>> {
        let sources = Some(scope.star_sources(reference)).filter(|s| !s.is_empty())?;
        let mut star = Vec::new();
        for Source {
            reference,
            table,
            renames,
            ..
        } in &sources
        {
            if star.len() > MAX_COLUMNS {
                break;
            }
            let table = table.named()?;
            let mut columns = self
                .virtual_columns(table)
                .map(<[Column]>::to_vec)
                .or_else(|| {
                    self.schema.table(table).map(|columns| {
                        columns
                            .iter()
                            .filter(|col| !col.invisible)
                            .map(|col| {
                                Column::from_typed(
                                    col.output_name(),
                                    col.typed(self.dialect),
                                    Nullability::declared(col.not_null),
                                )
                            })
                            .collect()
                    })
                })?;
            for column in &mut columns {
                let key = self.column_key(&column.name);
                column.nullability = self.facts.column(reference, &key, column.nullability);
                column.null = false;
            }
            for (rename, column) in renames.iter().flat_map(|r| r.iter()).zip(&mut columns) {
                column.name.clone_from(&rename.alias);
            }
            star.append(&mut columns);
        }
        Some(star)
    }

    pub(super) fn schema_star_columns(
        &self,
        reference: Option<&str>,
        scope: &Scope,
    ) -> Option<Vec<SchemaColumn>> {
        let sources = Some(scope.star_sources(reference)).filter(|s| !s.is_empty())?;
        let mut star = Vec::new();
        for source in &sources {
            if source.renames.as_ref().is_some_and(|r| r.repeats_a_name()) {
                return None;
            }
            let columns = self.schema.table(source.table.named()?)?;
            let start = star.len();
            star.extend(columns.iter().filter(|col| !col.invisible).cloned());
            for (rename, column) in source
                .renames
                .iter()
                .flat_map(|r| r.iter())
                .zip(&mut star[start..])
            {
                column.name.clone_from(&rename.alias);
                column.ident.clone_from(&rename.spelling);
            }
        }
        Some(star)
    }
}
