use sqlparser::ast::{Distinct, Expr, Select, SelectItem, Spanned};

use crate::catalog::fold;
use crate::diagnostics::Rule;

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::grouping::position;

impl Analyzer<'_> {
    pub(super) fn check_distinct_on(&self, select: &Select, order_by: &[&Expr]) {
        let Some(Distinct::On(distinct)) = &select.distinct else {
            return;
        };
        if self.dialect != SqlDialect::Postgres || !self.diag.enabled() || order_by.is_empty() {
            return;
        }
        let Some(wanted) = distinct
            .iter()
            .map(|key| distinct_key(self.dialect, key, select))
            .collect::<Option<Vec<_>>>()
        else {
            return;
        };
        let mut covered = Vec::new();
        for key in order_by {
            if wanted.iter().all(|column| covered.contains(column)) {
                return;
            }
            let Some(column) = distinct_key(self.dialect, key, select) else {
                return;
            };
            if !wanted.contains(&column) {
                let _at = self.diag.at(key.span());
                self.diag.record(
                    Rule::RejectedQuery,
                    "PostgreSQL rejects `DISTINCT ON` expressions that are not the leading `ORDER BY` expressions",
                );
                return;
            }
            covered.push(column);
        }
    }
}

fn distinct_key(dialect: SqlDialect, key: &Expr, select: &Select) -> Option<String> {
    if let Some(n) = position(key, dialect) {
        let item = select
            .projection
            .get(usize::try_from(n).ok()?.checked_sub(1)?)?;
        return match item {
            SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } => {
                input_column(dialect, expr)
            }
            _ => None,
        };
    }
    let Expr::Identifier(ident) = key else {
        return input_column(dialect, key);
    };
    let name = fold(ident, dialect);
    let mut outputs = select.projection.iter().filter_map(|item| match item {
        SelectItem::ExprWithAlias { expr, alias } => {
            (fold(alias, dialect) == name).then_some(Some(expr))
        }
        SelectItem::UnnamedExpr(expr) => {
            (input_column(dialect, expr).as_ref() == Some(&name)).then_some(Some(expr))
        }
        _ => Some(None),
    });
    match outputs.next() {
        Some(Some(expr)) => input_column(dialect, expr),
        Some(None) => None,
        None => Some(name),
    }
}

fn input_column(dialect: SqlDialect, expr: &Expr) -> Option<String> {
    match expr {
        Expr::Identifier(ident) => Some(fold(ident, dialect)),
        Expr::CompoundIdentifier(parts) => parts.last().map(|part| fold(part, dialect)),
        Expr::Nested(expr) => input_column(dialect, expr),
        _ => None,
    }
}
