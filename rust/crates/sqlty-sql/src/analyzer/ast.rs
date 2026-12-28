use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, BinaryOperator, CaseWhen, DoUpdate, Expr, Query, Select, SetExpr, Value,
    Visit, Visitor,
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

pub(crate) fn outside_queries(node: &impl Visit, test: impl Fn(&Expr) -> bool) -> bool {
    struct Find<F> {
        test: F,
        queries: usize,
    }
    impl<F: Fn(&Expr) -> bool> Visitor for Find<F> {
        type Break = ();
        fn pre_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
            self.queries += 1;
            ControlFlow::Continue(())
        }
        fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
            self.queries -= 1;
            ControlFlow::Continue(())
        }
        fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
            match self.queries == 0 && (self.test)(expr) {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            }
        }
    }
    node.visit(&mut Find { test, queries: 0 }).is_break()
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
