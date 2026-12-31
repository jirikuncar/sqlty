use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, visit_expressions_mut, BinaryOperator, CaseWhen, DoUpdate, Expr, Select,
    SelectItem, SetExpr, Value, Visit,
};

use super::functions::{arg_list, function_name};
use super::input::PSYCOPG;
use super::table_functions::table_args;

pub(crate) fn is_do_select(update: &DoUpdate) -> bool {
    update.assignments.is_empty()
}

pub(crate) fn conjuncts(expr: &Expr) -> Vec<&Expr> {
    match expr {
        Expr::BinaryOp {
            left,
            op: BinaryOperator::And,
            right,
        } => {
            let mut found = conjuncts(left);
            found.extend(conjuncts(right));
            found
        }
        Expr::Nested(inner) => conjuncts(inner),
        other => vec![other],
    }
}

pub(crate) fn case_results<'a>(
    conditions: &'a [CaseWhen],
    otherwise: Option<&'a Expr>,
) -> impl Iterator<Item = &'a Expr> {
    conditions.iter().map(|when| &when.result).chain(otherwise)
}

pub(crate) fn always_holds(expr: &Expr, null: bool) -> bool {
    let holds = |value: &Value| *value == Value::Boolean(true) || null && *value == Value::Null;
    match expr {
        Expr::Value(value) => holds(&value.value),
        Expr::Nested(inner) => always_holds(inner, null),
        Expr::BinaryOp {
            left,
            op: BinaryOperator::Or,
            right,
        } => always_holds(left, null) || always_holds(right, null),
        Expr::BinaryOp {
            left,
            op: BinaryOperator::Eq,
            right,
        } => matches!(
            (&**left, &**right),
            (Expr::Value(a), Expr::Value(b))
                if (a.value == b.value && !matches!(a.value, Value::Null | Value::Placeholder(_)))
                    || (null && (a.value == Value::Null || b.value == Value::Null))
        ),
        _ => false,
    }
}

pub(super) fn equal_sides(expr: &Expr) -> Option<(&Expr, &Expr)> {
    match expr {
        Expr::IsNotDistinctFrom(left, right)
        | Expr::BinaryOp {
            left,
            op: BinaryOperator::Eq,
            right,
        } => Some((left, right)),
        _ => None,
    }
}

pub(super) fn equalities(expr: &Expr) -> Vec<(&Expr, &Expr)> {
    let Expr::BinaryOp {
        left,
        op: BinaryOperator::Eq,
        right,
    } = strip(expr)
    else {
        return Vec::new();
    };
    match (row_items(left), row_items(right)) {
        (Some(lefts), Some(rights)) if lefts.len() == rights.len() => {
            lefts.into_iter().zip(rights).collect()
        }
        _ => vec![(left, right)],
    }
}

pub(super) fn row_items(expr: &Expr) -> Option<Vec<&Expr>> {
    match strip(expr) {
        Expr::Tuple(items) => Some(items.iter().collect()),
        Expr::Function(func) if function_name(func) == "ROW" => {
            Some(table_args(arg_list(&func.args)))
        }
        _ => None,
    }
}

pub(crate) fn strip(expr: &Expr) -> &Expr {
    match expr {
        Expr::Nested(inner) => strip(inner),
        other => other,
    }
}

pub(super) fn selects_into(body: &SetExpr) -> bool {
    match body {
        SetExpr::Select(select) => select.into.is_some(),
        SetExpr::SetOperation { left, .. } => selects_into(left),
        SetExpr::Query(query) => selects_into(&query.body),
        _ => false,
    }
}

pub(super) fn is_star(item: &SelectItem) -> bool {
    matches!(
        item,
        SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(..)
    )
}

pub(super) fn leftmost_select(body: &SetExpr) -> Option<&Select> {
    match body {
        SetExpr::Select(select) => Some(select),
        SetExpr::SetOperation { left, .. } => leftmost_select(left),
        SetExpr::Query(query) => leftmost_select(&query.body),
        _ => None,
    }
}

pub(super) fn has_placeholder<V: Visit>(value: &V) -> bool {
    let found = visit_expressions(value, |expr| match expr {
        Expr::Value(value) if matches!(value.value, Value::Placeholder(_)) => {
            ControlFlow::Break(())
        }
        _ => ControlFlow::Continue(()),
    });
    found.is_break()
}

pub(super) fn reads_a_column<V: Visit>(value: &V) -> bool {
    let found = visit_expressions(value, |expr| match expr {
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) => ControlFlow::Break(()),
        _ => ControlFlow::Continue(()),
    });
    found.is_break()
}

pub(crate) fn listed(expr: &Expr) -> Option<(&Expr, &[Expr])> {
    match expr {
        Expr::In {
            expr,
            target: sqlparser::ast::InTarget::List(list),
            negated: false,
            ..
        } => Some((expr, list)),
        _ => None,
    }
}

pub(super) fn tests_null(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::IsNull(_)
            | Expr::IsNotNull(_)
            | Expr::IsTrue(_)
            | Expr::IsNotTrue(_)
            | Expr::IsFalse(_)
            | Expr::IsNotFalse(_)
            | Expr::IsUnknown(_)
            | Expr::IsNotUnknown(_)
            | Expr::IsDistinctFrom(..)
            | Expr::IsNotDistinctFrom(..)
    )
}

pub(super) fn as_written(expr: &Expr) -> String {
    let mut written = expr.clone();
    let _ = visit_expressions_mut(&mut written, |part| {
        if let Expr::Value(value) = part {
            if matches!(&value.value, Value::Placeholder(text) if PSYCOPG.contains(&text.as_str()))
            {
                value.value = Value::Placeholder("%s".to_string());
            }
        }
        ControlFlow::<()>::Continue(())
    });
    written.to_string()
}
