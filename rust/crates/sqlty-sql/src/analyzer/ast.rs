use std::ops::ControlFlow;

use sqlparser::ast::{visit_expressions, BinaryOperator, Expr, Select, SetExpr, Value, Visit};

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

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use sqlparser::ast::Statement;

    use super::super::dialect::SqlDialect;
    use super::super::test_support::statement;
    use super::*;

    #[test]
    fn leftmost_select_descends_into_set_operations() {
        let name = |sql: &str| {
            let Statement::Query(query) = statement(sql, SqlDialect::Postgres) else {
                panic!("not a query");
            };
            leftmost_select(&query.body).map(|select| select.projection[0].to_string())
        };
        assert_eq!(name("SELECT 1 AS a").as_deref(), Some("1 AS a"));
        assert_eq!(
            name("SELECT 1 AS a UNION SELECT 2 AS b").as_deref(),
            Some("1 AS a")
        );
        assert_eq!(
            name("(SELECT 3 AS c) UNION SELECT 2 AS b").as_deref(),
            Some("3 AS c")
        );
        assert_eq!(name("VALUES (1)"), None);
    }
}
