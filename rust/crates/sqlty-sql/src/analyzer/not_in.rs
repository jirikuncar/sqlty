use sqlparser::ast::{
    Expr, Ident, InTarget, Query, SelectItem, SetExpr, Spanned, TableFactor, Value,
};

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
        let mut replacement = None;
        let message = match target {
            InTarget::Subquery(subquery) if !has_placeholder(subquery.as_ref()) => {
                let columns = self.subquery_columns(subquery, scope, Reporting::Silent);
                let Ok(Some([column])) = columns.as_ref().as_ref().map(Option::as_deref) else {
                    return;
                };
                if column.nullability != Nullability::Nullable {
                    return;
                }
                replacement = not_exists(left, subquery);
                let named = match column.name.as_str() {
                    "?column?" => "a subquery column".to_string(),
                    name => format!("`{name}`"),
                };
                format!(
                    "`NOT IN` over {named}, which can be NULL, is never true when it holds a NULL: use `NOT EXISTS`"
                )
            }
            InTarget::List(list) if list.iter().any(is_null) => {
                "`NOT IN` a list holding NULL is never true: drop the NULL".to_string()
            }
            _ => return,
        };
        let _at = self.diag.at(left.span().union(&expr.span()));
        self.diag.warn(NameDiagnostic {
            replacement,
            ..NameDiagnostic::new(Rule::NullableNotIn, message)
        });
    }
}

fn is_null(expr: &Expr) -> bool {
    match expr {
        Expr::Value(value) => value.value == Value::Null,
        Expr::Nested(inner) => is_null(inner),
        _ => false,
    }
}

fn not_exists(left: &Expr, subquery: &Query) -> Option<String> {
    let Expr::CompoundIdentifier(parts) = left else {
        return None;
    };
    let qualifier = parts.iter().rev().nth(1)?;
    let SetExpr::Select(select) = subquery.body.as_ref() else {
        return None;
    };
    let plain = subquery.with.is_none()
        && subquery.order_by.is_none()
        && subquery.limit_clause.is_none()
        && subquery.fetch.is_none()
        && select.distinct.is_none()
        && select.group_by == sqlparser::ast::GroupByExpr::Expressions(Vec::new(), Vec::new())
        && select.having.is_none();
    let [SelectItem::UnnamedExpr(column @ (Expr::Identifier(_) | Expr::CompoundIdentifier(_)))] =
        select.projection.as_slice()
    else {
        return None;
    };
    let relations = select.from.iter().flat_map(|from| {
        std::iter::once(&from.relation).chain(from.joins.iter().map(|join| &join.relation))
    });
    let bound: Option<Vec<&Ident>> = relations.map(bound_name).collect();
    if !plain
        || bound?
            .iter()
            .any(|name| name.value.eq_ignore_ascii_case(&qualifier.value))
    {
        return None;
    }
    let from = select
        .from
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let filter = match &select.selection {
        Some(selection) => format!("({selection}) AND "),
        None => String::new(),
    };
    Some(format!(
        "NOT EXISTS (SELECT 1 FROM {from} WHERE {filter}{column} = {left}"
    ))
}

fn bound_name(relation: &TableFactor) -> Option<&Ident> {
    match relation {
        TableFactor::Table { name, alias, .. } => match alias {
            Some(alias) => Some(&alias.name),
            None => name.0.last()?.as_ident(),
        },
        _ => None,
    }
}
