use sqlparser::ast::{
    Expr, GroupByExpr, Ident, InTarget, JoinOperator, Query, Select, SelectItem, SetExpr, Spanned,
    TableFactor, Value,
};

use super::ast::has_placeholder;
use super::context::Analyzer;
use super::memo::Reporting;
use super::sources::Scope;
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
                let left_known = self.nullability(left, scope, &self.facts) == Nullability::NonNull;
                replacement = not_exists(left, subquery).filter(|_| left_known);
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
    let qualifiers = &parts[..parts.len() - 1];
    let Query {
        with: None,
        body,
        order_by: None,
        limit_clause: None,
        fetch: None,
        locks,
        for_clause: None,
        settings: None,
        format_clause: None,
        pipe_operators,
    } = subquery
    else {
        return None;
    };
    let SetExpr::Select(select) = body.as_ref() else {
        return None;
    };
    let Select {
        distinct: None,
        select_modifiers: None,
        top: None,
        projection,
        exclude: None,
        into: None,
        from,
        lateral_views,
        prewhere: None,
        selection,
        connect_by,
        group_by: GroupByExpr::Expressions(grouped, grouping_modifiers),
        cluster_by,
        distribute_by,
        sort_by,
        having: None,
        named_window,
        qualify: None,
        value_table_mode: None,
        ..
    } = select.as_ref()
    else {
        return None;
    };
    let plain = [
        locks.is_empty(),
        pipe_operators.is_empty(),
        lateral_views.is_empty(),
        connect_by.is_empty(),
        grouped.is_empty(),
        grouping_modifiers.is_empty(),
        cluster_by.is_empty(),
        distribute_by.is_empty(),
        sort_by.is_empty(),
        named_window.is_empty(),
    ];
    let [SelectItem::UnnamedExpr(column @ (Expr::Identifier(_) | Expr::CompoundIdentifier(_)))] =
        projection.as_slice()
    else {
        return None;
    };
    let last = from.last()?;
    let ends_exactly = match selection {
        Some(selection) => ends_on_its_last_token(selection),
        None => last
            .joins
            .last()
            .is_none_or(|join| matches!(join.join_operator, JoinOperator::CrossJoin(_))),
    };
    let relations = from.iter().flat_map(|from| {
        std::iter::once(&from.relation).chain(from.joins.iter().map(|join| &join.relation))
    });
    let bound: Option<Vec<&Ident>> = relations.map(bound_name).collect();
    let captured = bound?.iter().any(|name| {
        qualifiers
            .iter()
            .any(|part| part.value.eq_ignore_ascii_case(&name.value))
    });
    if !plain.iter().all(|&plain| plain) || !ends_exactly || captured {
        return None;
    }
    let from = from
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let filter = match selection {
        Some(selection) => format!("({selection}) AND "),
        None => String::new(),
    };
    Some(format!(
        "NOT EXISTS (SELECT 1 FROM {from} WHERE {filter}{column} = {left}"
    ))
}

fn ends_on_its_last_token(expr: &Expr) -> bool {
    match expr {
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) | Expr::Value(_) => true,
        Expr::BinaryOp { right, .. } => ends_on_its_last_token(right),
        Expr::UnaryOp { expr, .. } => ends_on_its_last_token(expr),
        _ => false,
    }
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
