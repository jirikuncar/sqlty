use sqlparser::ast::{
    BinaryOperator, Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments, InTarget,
    UnaryOperator,
};

use super::ast::{equal_sides, strip};
use super::functions::function_name;

#[derive(Clone, Copy)]
enum Is {
    True,
    False,
    Known,
}

const NULL_OF_NULL: [&str; 6] = ["ABS", "DATE", "DATE_TRUNC", "LENGTH", "LOWER", "UPPER"];

pub(super) fn rejecting_null(term: &Expr) -> Vec<&Expr> {
    let mut columns = Vec::new();
    let mut left = vec![(Is::True, term)];
    while let Some((is, expr)) = left.pop() {
        match expr {
            Expr::Nested(inner) => left.push((is, inner)),
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => columns.push(expr),
            _ => {
                let truths = truths(is, expr);
                if truths.is_empty() {
                    left.extend(operands(is, expr).into_iter().map(|expr| (Is::Known, expr)));
                }
                left.extend(truths);
            }
        }
    }
    columns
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
        _ => Vec::new(),
    }
}

fn operands(is: Is, expr: &Expr) -> Vec<&Expr> {
    use BinaryOperator::{And, Or, Spaceship};
    match (is, expr) {
        (Is::True, Expr::IsNotNull(expr))
        | (
            Is::True,
            Expr::In {
                expr,
                negated: false,
                ..
            },
        ) => elements(expr),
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
                op: And | Or | Spaceship,
                ..
            },
        ) => Vec::new(),
        (Is::True, Expr::BinaryOp { left, right, .. }) if equal_sides(expr).is_some() => {
            [elements(left), elements(right)].concat()
        }
        (_, Expr::BinaryOp { left, right, .. }) => vec![left, right],
        (_, Expr::Like { expr, pattern, .. } | Expr::ILike { expr, pattern, .. }) => {
            vec![expr, pattern]
        }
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
            arguments(func)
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

fn arguments(func: &Function) -> Vec<&Expr> {
    let FunctionArguments::List(list) = &func.args else {
        return Vec::new();
    };
    (list.args.iter())
        .filter_map(|argument| match argument {
            FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) => Some(expr),
            _ => None,
        })
        .collect()
}
