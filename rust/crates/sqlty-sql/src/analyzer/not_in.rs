use sqlparser::ast::{Expr, InTarget, Spanned, Value};

use super::ast::has_placeholder;
use super::memo::Reporting;
use super::query::Analyzer;
use super::scope::Scope;
use crate::column::Nullability;
use crate::diagnostics::{NameDiagnostic, Rule};

impl Analyzer<'_> {
    pub(super) fn check_not_in(&self, expr: &Expr, scope: &Scope) {
        let Expr::In {
            expr: left,
            target,
            negated: true,
            ..
        } = expr
        else {
            return;
        };
        let message = match target {
            InTarget::Subquery(subquery) if !has_placeholder(subquery.as_ref()) => {
                let columns = self.subquery_columns(subquery, scope, Reporting::Silent);
                let Ok(Some(columns)) = &*columns else {
                    return;
                };
                let [column] = columns.as_slice() else {
                    return;
                };
                if column.nullability != Nullability::Nullable {
                    return;
                }
                format!(
                    "`NOT IN` over `{}`, which can be NULL, is never true when it holds a NULL: use `NOT EXISTS`",
                    column.name
                )
            }
            InTarget::List(list) if list.iter().any(is_null) => {
                "`NOT IN` a list holding NULL is never true: drop the NULL".to_string()
            }
            _ => return,
        };
        let _at = self.diag.at(left.span().union(&expr.span()));
        self.diag
            .warn(NameDiagnostic::new(Rule::NullableNotIn, message));
    }
}

fn is_null(expr: &Expr) -> bool {
    match expr {
        Expr::Value(value) => value.value == Value::Null,
        Expr::Nested(inner) => is_null(inner),
        _ => false,
    }
}
