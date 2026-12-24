use std::collections::BTreeSet;

use sqlparser::ast::{BinaryOperator, Expr, InTarget, UnaryOperator, Value};

use super::ast::{equal_sides, strip};
use super::functions::{function_name, positional_args};

#[derive(Clone, Copy)]
enum Is {
    True,
    False,
    Known,
}

const NULL_OF_NULL: [&str; 6] = ["ABS", "DATE", "DATE_TRUNC", "LENGTH", "LOWER", "UPPER"];

pub(super) fn rejecting_null<'e, R: Ord>(
    term: &'e Expr,
    row: &dyn Fn(&'e Expr) -> Option<R>,
) -> Vec<R> {
    rejecting(Is::True, term, row)
}

fn rejecting<'e, R: Ord>(is: Is, term: &'e Expr, row: &dyn Fn(&'e Expr) -> Option<R>) -> Vec<R> {
    let mut rows = Vec::new();
    let mut left = vec![(is, term)];
    while let Some((is, expr)) = left.pop() {
        if let Some(op) = either(is) {
            let branches = chain(expr, op);
            if branches.len() > 1 {
                rows.extend(in_each(is, &branches, row));
                continue;
            }
        }
        match expr {
            Expr::Nested(inner) => left.push((is, inner)),
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => rows.extend(row(expr)),
            _ => {
                let truths = truths(is, expr);
                if truths.is_empty() {
                    left.extend(operands(is, expr).into_iter().map(|expr| (Is::Known, expr)));
                }
                left.extend(truths);
            }
        }
    }
    rows
}

fn either(is: Is) -> Option<&'static BinaryOperator> {
    match is {
        Is::True => Some(&BinaryOperator::Or),
        Is::False => Some(&BinaryOperator::And),
        Is::Known => None,
    }
}

fn chain<'e>(mut expr: &'e Expr, of: &BinaryOperator) -> Vec<&'e Expr> {
    let mut links = Vec::new();
    while let Expr::BinaryOp { left, op, right } = expr {
        if op != of {
            break;
        }
        links.push(&**right);
        expr = left;
    }
    links.push(expr);
    links
}

fn in_each<'e, R: Ord>(
    is: Is,
    branches: &[&'e Expr],
    row: &dyn Fn(&'e Expr) -> Option<R>,
) -> Vec<R> {
    let mut found = branches
        .iter()
        .map(|branch| BTreeSet::from_iter(rejecting(is, *branch, row)));
    let mut shared = found.next().unwrap_or_default();
    while !shared.is_empty() {
        let Some(other) = found.next() else {
            break;
        };
        shared.retain(|row| other.contains(row));
    }
    shared.into_iter().collect()
}

fn truths(is: Is, expr: &Expr) -> Vec<(Is, &Expr)> {
    use BinaryOperator::{And, Or};
    let not = UnaryOperator::Not;
    match (is, expr) {
        (Is::True, Expr::UnaryOp { op, expr }) if *op == not => vec![(Is::False, expr)],
        (Is::False, Expr::UnaryOp { op, expr }) if *op == not => vec![(Is::True, expr)],
        (Is::True, Expr::IsTrue(expr)) | (Is::False, Expr::IsNotTrue(expr)) => {
            vec![(Is::True, expr)]
        }
        (Is::True, Expr::IsFalse(expr)) | (Is::False, Expr::IsNotFalse(expr)) => {
            vec![(Is::False, expr)]
        }
        (
            Is::True,
            Expr::BinaryOp {
                left,
                op: And,
                right,
            },
        )
        | (
            Is::False,
            Expr::BinaryOp {
                left,
                op: Or,
                right,
            },
        ) => vec![(is, left), (is, right)],
        (Is::True, Expr::IsNotUnknown(expr)) | (Is::False, Expr::IsUnknown(expr)) => {
            vec![(Is::Known, expr)]
        }
        _ => Vec::new(),
    }
}

fn operands(is: Is, expr: &Expr) -> Vec<&Expr> {
    use BinaryOperator::{And, Or, Spaceship, StringConcat};
    match (is, expr) {
        (
            Is::True,
            Expr::IsNotNull(expr)
            | Expr::In {
                expr,
                negated: false,
                ..
            },
        ) => elements(expr),
        (Is::True, Expr::IsDistinctFrom(expr, null)) if is_null(null) => vec![expr],
        (Is::True, Expr::IsNotDistinctFrom(expr, value)) if is_constant(value) => vec![expr],
        (Is::False, Expr::IsNull(expr)) | (Is::True, Expr::AnyOp { left: expr, .. }) => vec![expr],
        (
            Is::True,
            Expr::Between {
                expr,
                negated: false,
                low,
                high,
            },
        ) => vec![expr, low, high],
        (
            _,
            Expr::BinaryOp {
                op: And | Or | Spaceship | StringConcat,
                ..
            },
        ) => Vec::new(),
        (Is::True, Expr::BinaryOp { left, right, .. }) if equal_sides(expr).is_some() => {
            [elements(left), elements(right)].concat()
        }
        (_, Expr::BinaryOp { left, right, .. }) => vec![left, right],
        (
            _,
            Expr::Like { expr, pattern, .. }
            | Expr::ILike { expr, pattern, .. }
            | Expr::SimilarTo { expr, pattern, .. },
        ) => vec![expr, pattern],
        (
            _,
            Expr::In {
                expr,
                target: InTarget::List(items),
                ..
            },
        ) if !items.is_empty() => vec![expr],
        (_, Expr::Between { expr, .. } | Expr::Cast { expr, .. } | Expr::UnaryOp { expr, .. }) => {
            vec![expr]
        }
        (_, Expr::Function(func)) if NULL_OF_NULL.contains(&function_name(func).as_str()) => {
            positional_args(&func.args)
        }
        _ => Vec::new(),
    }
}

fn elements(expr: &Expr) -> Vec<&Expr> {
    match strip(expr) {
        Expr::Tuple(elements) => elements.iter().collect(),
        expr => vec![expr],
    }
}

fn is_null(expr: &Expr) -> bool {
    matches!(strip(expr), Expr::Value(value) if value.value == Value::Null)
}

fn is_constant(expr: &Expr) -> bool {
    matches!(strip(expr), Expr::Value(value) if !matches!(value.value, Value::Null | Value::Placeholder(_)))
}
