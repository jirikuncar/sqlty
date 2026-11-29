//! `column-alias-count`: a column alias list that does not fit the relation it renames.

use std::rc::Rc;

use sqlparser::ast::TableAlias;
use sqlparser::tokenizer::Span;

use super::dialect::SqlDialect;
use super::names::alias_name;
use super::query::{Analyzer, Column};
use super::scope::Source;
use crate::diagnostics::Rule;

/// What a column alias list renames.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Renamed {
    Cte,
    Derived,
    Function,
    Table,
}

impl Analyzer<'_> {
    /// Records `column-alias-count` when `alias` names more columns than `columns`, or
    /// fewer where the database also rejects that; skipped for a width not known.
    pub(super) fn check_alias_count(
        &self,
        alias: &TableAlias,
        columns: &[Column],
        renamed: Renamed,
    ) {
        // A function of one composite or untyped column returns its fields.
        let composite = renamed == Renamed::Function
            && matches!(columns, [column] if column.python_type.is_none());
        if alias.columns.is_empty() || composite || columns.iter().any(Column::is_unknown_star) {
            return;
        }
        self.check_alias_width(alias, columns.len(), renamed);
    }

    /// [`Self::check_alias_count`] of a relation `width` columns wide.
    pub(super) fn check_alias_width(&self, alias: &TableAlias, width: usize, renamed: Renamed) {
        let names = alias.columns.len();
        if names == 0 || names == width || !self.diag.enabled() {
            return;
        }
        // PostgreSQL keeps the remaining names of a shorter list; MySQL and SQLite do not.
        let judged = match self.dialect {
            SqlDialect::Postgres => names > width,
            SqlDialect::Other("duckdb") => {
                names > width && matches!(renamed, Renamed::Derived | Renamed::Table)
            }
            SqlDialect::MySql => matches!(renamed, Renamed::Cte | Renamed::Derived),
            SqlDialect::Sqlite => renamed == Renamed::Cte,
            _ => false,
        };
        if !judged {
            return;
        }
        let _at = self.diag.at(Span::union_iter(
            alias.columns.iter().map(|column| column.name.span),
        ));
        self.diag.record(
            Rule::ColumnAliasCount,
            format!(
                "`{}` has {} but {}",
                alias.name.value,
                count(width, "column"),
                count(names, "alias"),
            ),
        );
    }

    /// Checks the alias list of a schema table read under `alias` and renames the columns
    /// of `source` by it.
    pub(super) fn rename_schema_table(&self, alias: &TableAlias, source: &mut Source) {
        let Some(columns) = source
            .table
            .named()
            .and_then(|table| self.schema.table(table))
        else {
            return;
        };
        self.check_alias_width(alias, columns.len(), Renamed::Table);
        let visible = columns.iter().filter(|column| !column.invisible);
        source.renames = self.renames(alias, visible.map(|column| column.name.clone()));
    }

    /// The `(alias, column)` pairs `alias` renames the columns named `columns` by, in order;
    /// `None` without an alias list.
    pub(super) fn renames(
        &self,
        alias: &TableAlias,
        columns: impl Iterator<Item = String>,
    ) -> Option<Rc<[(String, String)]>> {
        if alias.columns.is_empty() {
            return None;
        }
        let names = alias
            .columns
            .iter()
            .map(|c| alias_name(&c.name, self.dialect));
        Some(names.zip(columns).collect())
    }

    /// The column of `source` that `column` names through its alias list: `Some(None)` for
    /// the column of that name, `Some(Some(original))` for one the list renamed, `None` for
    /// a name the list replaced.
    pub(super) fn original_column<'s>(
        &self,
        source: &'s Source,
        column: &str,
    ) -> Option<Option<&'s str>> {
        let Some(renames) = &source.renames else {
            return Some(None);
        };
        if let Some((_, original)) = renames
            .iter()
            .find(|(alias, _)| self.same_column(alias, column))
        {
            return Some(Some(original));
        }
        let replaced = renames
            .iter()
            .any(|(_, original)| self.same_column(original, column));
        (!replaced).then_some(None)
    }
}

fn count(n: usize, noun: &str) -> String {
    match (n, noun) {
        (1, _) => format!("1 {noun}"),
        (_, "alias") => format!("{n} aliases"),
        _ => format!("{n} {noun}s"),
    }
}
