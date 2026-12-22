use sqlparser::ast::TableAlias;
use sqlparser::tokenizer::Span;

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::sources::{Renames, Source};
use crate::column::Column;
use crate::diagnostics::Rule;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Renamed {
    Cte,
    Derived,
    Function,
    Table,
}

impl Analyzer<'_> {
    pub(super) fn check_alias_count(
        &self,
        alias: &TableAlias,
        columns: &[Column],
        renamed: Renamed,
    ) {
        let composite = renamed == Renamed::Function
            && matches!(columns, [column] if column.python_type.is_none()
                || column.sql_type.as_deref().is_some_and(|ty| self.schema.composite(&ty.to_lowercase()).is_some()));
        if alias.columns.is_empty() || composite || columns.iter().any(Column::is_unknown_star) {
            return;
        }
        self.check_alias_width(alias, columns.len(), renamed);
    }

    pub(super) fn check_alias_width(&self, alias: &TableAlias, width: usize, renamed: Renamed) {
        let names = alias.columns.len();
        if names == 0 || names == width || !self.diag.enabled() {
            return;
        }
        let judged = match self.dialect {
            SqlDialect::Postgres(_) => names > width,
            SqlDialect::Other("duckdb") => {
                names > width && matches!(renamed, Renamed::Derived | Renamed::Table)
            }
            SqlDialect::MySql(_) => matches!(renamed, Renamed::Cte | Renamed::Derived),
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
        source.renames = Renames::new(alias, visible.map(|c| c.name.clone()), self.dialect);
    }
}

fn count(n: usize, noun: &str) -> String {
    match (n, noun) {
        (1, _) => format!("1 {noun}"),
        (_, "alias") => format!("{n} aliases"),
        _ => format!("{n} {noun}s"),
    }
}
