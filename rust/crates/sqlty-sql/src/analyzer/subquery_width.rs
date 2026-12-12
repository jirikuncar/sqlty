use rustc_hash::FxHashSet;
use sqlparser::ast::{BinaryOperator, Expr, Function, FunctionArguments, InTarget, Query, Spanned};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::memo::Reporting;
use super::names::object_name;
use super::sources::Scope;
use crate::column::Column;
use crate::diagnostics::Rule;

impl Analyzer<'_> {
    pub(super) fn check_subquery_width(
        &self,
        expr: &Expr,
        scope: &Scope,
        rows: &mut FxHashSet<*const Query>,
    ) {
        let Some(database) = database(self.dialect) else {
            return;
        };
        match expr {
            Expr::In {
                expr: left,
                target: InTarget::Subquery(query),
                ..
            } => self.check_against(query, left, scope, rows, database),
            Expr::AnyOp { left, right, .. } | Expr::AllOp { left, right, .. }
                if self.dialect != SqlDialect::Sqlite =>
            {
                if let Some(query) = subquery(right) {
                    self.check_against(query, left, scope, rows, database);
                }
            }
            Expr::IsDistinctFrom(left, right) | Expr::IsNotDistinctFrom(left, right)
                if !matches!(self.dialect, SqlDialect::Postgres(_)) =>
            {
                self.check_row_operands(left, right, scope, rows, database);
            }
            Expr::BinaryOp { left, op, right } if self.compares_rows(op) => {
                self.check_row_operands(left, right, scope, rows, database);
            }
            Expr::Subquery(query) if !rows.contains(&std::ptr::from_ref(query.as_ref())) => {
                self.check_width(query, 1, scope, database);
            }
            _ => {}
        }
    }

    fn check_row_operands(
        &self,
        left: &Expr,
        right: &Expr,
        scope: &Scope,
        rows: &mut FxHashSet<*const Query>,
        database: &str,
    ) {
        if let Some(query) = subquery(right) {
            self.check_against(query, left, scope, rows, database);
        } else if let (Some(query), false) = (
            subquery(left),
            matches!(self.dialect, SqlDialect::Postgres(_)),
        ) {
            self.check_against(query, right, scope, rows, database);
        }
    }

    fn check_against(
        &self,
        query: &Query,
        other: &Expr,
        scope: &Scope,
        rows: &mut FxHashSet<*const Query>,
        database: &str,
    ) {
        let wanted = match (row_width(other), subquery(other)) {
            (Some(width), _) => Some(width),
            (None, Some(other)) if !matches!(self.dialect, SqlDialect::Postgres(_)) => {
                rows.insert(std::ptr::from_ref(other));
                self.subquery_width(other, scope)
            }
            (None, _) => Some(1),
        };
        rows.insert(std::ptr::from_ref(query));
        if let Some(wanted) = wanted {
            self.check_width(query, wanted, scope, database);
        }
    }

    fn subquery_width(&self, query: &Query, scope: &Scope) -> Option<usize> {
        let columns = self.subquery_columns(query, scope, Reporting::Silent);
        let columns = columns.as_ref().as_ref().ok()?.as_ref()?;
        (!columns.iter().any(Column::is_unknown_star)).then_some(columns.len())
    }

    fn compares_rows(&self, op: &BinaryOperator) -> bool {
        use BinaryOperator::*;
        matches!(op, Eq | NotEq | Lt | LtEq | Gt | GtEq)
            || matches!((op, self.dialect), (Spaceship, SqlDialect::MySql(_)))
    }

    pub(super) fn check_row_subquery(&self, query: &Query, wanted: usize, scope: &Scope) {
        if let Some(database) = database(self.dialect) {
            self.check_width(query, wanted, scope, database);
        }
    }

    fn check_width(&self, query: &Query, wanted: usize, scope: &Scope, database: &str) {
        let Some(width) = self.subquery_width(query, scope) else {
            return;
        };
        if width == wanted {
            return;
        }
        let _at = self.diag.at(query.span());
        self.diag.record(
            Rule::RejectedQuery,
            format!(
                "{database} rejects a subquery of {} where {wanted} {} expected",
                plural(width),
                if wanted == 1 { "is" } else { "are" },
            ),
        );
    }
}

fn database(dialect: SqlDialect) -> Option<&'static str> {
    match dialect {
        SqlDialect::Postgres(_) => Some("PostgreSQL"),
        SqlDialect::MySql(_) => Some("MySQL"),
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
        Expr::Function(Function {
            name,
            args: FunctionArguments::List(list),
            ..
        }) if object_name(name).eq_ignore_ascii_case("row") => Some(list.args.len()),
        Expr::Nested(inner) => row_width(inner),
        _ => None,
    }
}
