use std::ops::ControlFlow;

use sqlparser::ast::{BinaryOperator, Expr, InTarget, Query, Value, Visit, Visitor};

use super::dialect::SqlDialect;
use super::query::Analyzer;
use super::scope::Scope;
use super::sql_type::type_base;
use super::type_algebra::{is_arithmetic, numeric_rank, operand_type, python_kind};
use super::typed::Typed;
use crate::diagnostics::Rule;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Category {
    Number,
    String,
    Boolean,
    Date,
    Time,
    Interval,
    Json,
    Uuid,
    Array,
}

fn type_name(typed: &Typed) -> Option<&str> {
    match typed.sql() {
        Some(sql) => Some(sql),
        None if python_kind(typed) == Some("bool") => Some("BOOLEAN"),
        None => operand_type(typed),
    }
}

fn category(name: &str) -> Option<Category> {
    if name.starts_with("ARRAY") || name.ends_with("[]") {
        return Some(Category::Array);
    }
    let name = type_base(name);
    Some(match name {
        _ if numeric_rank(name).is_some() => Category::Number,
        "TEXT" | "VARCHAR" | "CHAR" => Category::String,
        "BOOLEAN" => Category::Boolean,
        "DATE" | "TIMESTAMP" | "TIMESTAMPTZ" => Category::Date,
        "TIME" | "TIMETZ" => Category::Time,
        "INTERVAL" => Category::Interval,
        "JSON" | "JSONB" => Category::Json,
        "UUID" => Category::Uuid,
        _ => return None,
    })
}

fn has_operator(op: &BinaryOperator, left: Category, right: Category) -> bool {
    use Category::*;
    if is_arithmetic(op) {
        return (left, right) == (Number, Number)
            || [left, right]
                .iter()
                .any(|side| matches!(side, Date | Time | Interval | Json));
    }
    left == right || matches!((left, right), (Time, Interval) | (Interval, Time))
}

fn is_comparison(op: &BinaryOperator) -> bool {
    use BinaryOperator::*;
    matches!(op, Eq | NotEq | Lt | LtEq | Gt | GtEq)
}

fn reads_unknown(expr: &Expr) -> bool {
    let mut found = false;
    let _ = expr.visit(&mut UnknownFinder(&mut found));
    found
}

struct UnknownFinder<'a>(&'a mut bool);

impl Visitor for UnknownFinder<'_> {
    type Break = ();

    fn pre_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        *self.0 = true;
        ControlFlow::Break(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if let Expr::Value(value) = expr {
            if matches!(value.value, Value::Null | Value::Placeholder(_)) {
                *self.0 = true;
                return ControlFlow::Break(());
            }
        }
        ControlFlow::Continue(())
    }
}

fn untyped_string(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Nested(inner) => untyped_string(inner),
        Expr::Value(value) => match &value.value {
            Value::SingleQuotedString(text) => Some(text),
            _ => None,
        },
        _ => None,
    }
}

fn parses_as(sql: &str, text: &str) -> bool {
    let text = text.trim();
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    match sql {
        "SMALLINT" | "INT" | "BIGINT" => {
            unsigned.bytes().any(|b| b.is_ascii_digit())
                && unsigned
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_')
        }
        "DECIMAL" | "NUMERIC" | "REAL" | "FLOAT" | "DOUBLE" => {
            let word = unsigned.to_ascii_lowercase();
            matches!(word.as_str(), "nan" | "inf" | "infinity")
                || unsigned.bytes().any(|b| b.is_ascii_digit())
                    && unsigned.bytes().all(|b| {
                        b.is_ascii_alphanumeric() || matches!(b, b'_' | b'.' | b'+' | b'-')
                    })
        }
        "BOOLEAN" => {
            let word = text.to_ascii_lowercase();
            !word.is_empty()
                && ["true", "false", "yes", "no", "on", "off", "1", "0"]
                    .iter()
                    .any(|full| full.starts_with(&word))
        }
        "UUID" => {
            let hex = text.trim_start_matches('{').trim_end_matches('}');
            hex.bytes().all(|b| b.is_ascii_hexdigit() || b == b'-')
                && hex.bytes().filter(u8::is_ascii_hexdigit).count() == 32
        }
        _ => true,
    }
}

impl Analyzer<'_> {
    pub(super) fn check_operands(
        &self,
        left: (&Expr, &Typed),
        op: &BinaryOperator,
        right: (&Expr, &Typed),
    ) {
        if self.dialect != SqlDialect::Postgres
            || !self.diag.enabled()
            || reads_unknown(left.0)
            || reads_unknown(right.0)
        {
            return;
        }
        let (l, r) = (type_name(left.1), type_name(right.1));
        for (sql, (other, _)) in [(l, right), (r, left)] {
            let (Some(sql), Some(text)) = (sql.map(type_base), untyped_string(other)) else {
                continue;
            };
            if !parses_as(sql, text) {
                let message = format!("`'{text}'` is not valid input for type {sql}");
                self.diag.record(Rule::RejectedQuery, message);
                return;
            }
        }
        let (Some(l), Some(r)) = (l, r) else {
            return;
        };
        let (Some(lc), Some(rc)) = (category(l), category(r)) else {
            return;
        };
        if !has_operator(op, lc, rc) {
            let message = format!("operator does not exist: {l} {op} {r}");
            self.diag.record(Rule::RejectedQuery, message);
        }
    }

    pub(super) fn check_operator(&self, expr: &Expr, scope: &Scope) {
        if self.dialect != SqlDialect::Postgres {
            return;
        }
        let compared = |left: &Expr, right: &Expr, op: &BinaryOperator| {
            if reads_unknown(left) || reads_unknown(right) {
                return;
            }
            let mark = self.diag.mark();
            let (Ok(l), Ok(r)) = (self.expr(left, scope), self.expr(right, scope));
            self.diag
                .retain_since(mark, |rule| rule == Rule::RejectedQuery);
            self.check_operands((left, &l), op, (right, &r));
        };
        match expr {
            Expr::BinaryOp { left, op, right } if is_comparison(op) => compared(left, right, op),
            Expr::In {
                expr,
                target: InTarget::List(list),
                ..
            } => {
                let common = list.len() > 1;
                for item in list {
                    if !(common
                        && (untyped_string(expr).is_some() || untyped_string(item).is_some()))
                    {
                        compared(expr, item, &BinaryOperator::Eq);
                    }
                }
            }
            Expr::Between {
                expr, low, high, ..
            } => {
                compared(expr, low, &BinaryOperator::GtEq);
                compared(expr, high, &BinaryOperator::LtEq);
            }
            _ => {}
        }
    }
}
