use sqlparser::ast::{BinaryOperator, Expr, InTarget, Query, Spanned};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::memo::Reporting;
use super::sources::Scope;
use crate::column::Column;
use crate::diagnostics::Rule;

impl Analyzer<'_> {
    pub(super) fn check_subquery_width(
        &self,
        expr: &Expr,
        scope: &Scope,
        rows: &mut Vec<*const Query>,
    ) {
        let Some(database) = database(self.dialect) else {
            return;
        };
        match expr {
            Expr::In {
                expr: left,
                target: InTarget::Subquery(query),
                ..
            } => {
                rows.push(std::ptr::from_ref(query.as_ref()));
                self.check_width(query, width(left), scope, database);
            }
            Expr::AnyOp { left, right, .. } | Expr::AllOp { left, right, .. }
                if self.dialect != SqlDialect::Sqlite =>
            {
                if let Some(query) = subquery(right) {
                    rows.push(std::ptr::from_ref(query));
                    self.check_width(query, width(left), scope, database);
                }
            }
            Expr::BinaryOp { left, op, right } if is_comparison(op) => {
                let sides = match self.dialect {
                    SqlDialect::Postgres => vec![(right, left)],
                    _ => vec![(left, right), (right, left)],
                };
                for (side, other) in sides {
                    if let (Some(query), Some(wanted @ 2..)) = (subquery(side), row_width(other)) {
                        rows.push(std::ptr::from_ref(query));
                        self.check_width(query, wanted, scope, database);
                    }
                }
            }
            Expr::Subquery(query) if !rows.contains(&std::ptr::from_ref(query.as_ref())) => {
                self.check_width(query, 1, scope, database);
            }
            _ => {}
        }
    }

    pub(super) fn check_row_subquery(&self, query: &Query, wanted: usize, scope: &Scope) {
        if let Some(database) = database(self.dialect) {
            self.check_width(query, wanted, scope, database);
        }
    }

    fn check_width(&self, query: &Query, wanted: usize, scope: &Scope, database: &str) {
        let columns = self.subquery_columns(query, scope, Reporting::Silent);
        let Ok(Some(columns)) = columns.as_ref().as_ref() else {
            return;
        };
        if columns.len() == wanted || columns.iter().any(Column::is_unknown_star) {
            return;
        }
        let _at = self.diag.at(query.span());
        self.diag.record(
            Rule::RejectedQuery,
            format!(
                "{database} rejects a subquery of {} where {wanted} {} expected",
                plural(columns.len()),
                if wanted == 1 { "is" } else { "are" },
            ),
        );
    }
}

fn database(dialect: SqlDialect) -> Option<&'static str> {
    match dialect {
        SqlDialect::Postgres => Some("PostgreSQL"),
        SqlDialect::MySql => Some("MySQL"),
        SqlDialect::Sqlite => Some("SQLite"),
        _ => None,
    }
}

fn plural(n: usize) -> String {
    match n {
        1 => "1 column".to_string(),
        n => format!("{n} columns"),
    }
}

fn subquery(expr: &Expr) -> Option<&Query> {
    match expr {
        Expr::Subquery(query) => Some(query),
        Expr::Nested(inner) => subquery(inner),
        _ => None,
    }
}

fn row_width(expr: &Expr) -> Option<usize> {
    match expr {
        Expr::Tuple(items) => Some(items.len()),
        Expr::Nested(inner) => row_width(inner),
        _ => None,
    }
}

fn width(expr: &Expr) -> usize {
    row_width(expr).unwrap_or(1)
}

fn is_comparison(op: &BinaryOperator) -> bool {
    use BinaryOperator::*;
    matches!(op, Eq | NotEq | Lt | LtEq | Gt | GtEq)
}
