use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, BinaryOperator, CaseWhen, DoUpdate, Expr, FunctionArg, ObjectName, Select,
    SetExpr, TableFactor, Value, Visit,
};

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

pub(super) fn called(factor: &TableFactor) -> Option<(&ObjectName, &[FunctionArg])> {
    match factor {
        TableFactor::Table { name, args, .. } => Some((name, &args.as_ref()?.args)),
        TableFactor::Function { name, args, .. } => Some((name, args)),
        _ => None,
    }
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
