use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, BinaryOperator, Expr, InTarget, LimitClause, Query, Spanned, Statement,
    Value, Visit, Visitor,
};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::expr::from_sql_type;
use super::sources::Scope;
use super::sql_type::{array_element, type_base};
use super::type_algebra::{is_arithmetic, numeric_rank, operand_type, python_kind};
use super::typed::Typed;
use crate::diagnostics::Rule;
use crate::pg_input::rejected;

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

pub(super) fn untyped_string(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Nested(inner) => untyped_string(inner),
        Expr::Value(value) => string_text(&value.value),
        _ => None,
    }
}

fn string_text(value: &Value) -> Option<&str> {
    match value {
        Value::SingleQuotedString(text) | Value::EscapedStringLiteral(text) => Some(text),
        Value::DollarQuotedString(quoted) => Some(&quoted.value),
        _ => None,
    }
}

fn holds_client_syntax(text: &str) -> bool {
    ["%s", "%(", "\\:"].iter().any(|mark| text.contains(mark))
}

impl Analyzer<'_> {
    pub(super) fn check_operands(
        &self,
        left: (&Expr, &Typed),
        op: &BinaryOperator,
        right: (&Expr, &Typed),
    ) {
        if !matches!(self.dialect, SqlDialect::Postgres(_))
            || !self.diag.enabled()
            || reads_unknown(left.0)
            || reads_unknown(right.0)
        {
            return;
        }
        let (l, r) = (type_name(left.1), type_name(right.1));
        for (sql, (other, _)) in [(l, right), (r, left)] {
            let coerced = sql.and_then(category).is_some_and(|category| {
                matches!(
                    category,
                    Category::Number | Category::String | Category::Boolean | Category::Uuid
                )
            });
            if is_arithmetic(op) && !coerced {
                continue;
            }
            if let (Some(sql), Some(text)) = (sql, untyped_string(other)) {
                if self.check_input(sql, text) {
                    return;
                }
            }
        }
        let (Some(l), Some(r)) = (l, r) else {
            return;
        };
        let (Some(lc), Some(rc)) = (category(l), category(r)) else {
            return;
        };
        if !has_operator(op, lc, rc) {
            self.no_operator(l, op, r);
        }
    }

    fn no_operator(&self, l: &str, op: impl std::fmt::Display, r: &str) {
        let message = format!("{} has no operator {l} {op} {r}", self.dialect.database());
        self.diag.record(Rule::RejectedQuery, message);
    }

    pub(super) fn check_input(&self, sql: &str, text: &str) -> bool {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) || holds_client_syntax(text) {
            return false;
        }
        let Some(name) = rejected(sql, text) else {
            return false;
        };
        let message = format!("`'{text}'` is not valid input for PostgreSQL `{name}`");
        self.diag.record(Rule::RejectedQuery, message);
        true
    }

    pub(super) fn check_cast_literals(&self, stmt: &Statement, text: &str) {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) || !text.contains(['\'', '$']) {
            return;
        }
        let _ = visit_expressions(stmt, |expr| {
            let cast = match expr {
                Expr::Cast {
                    expr, data_type, ..
                } => untyped_string(expr).map(|text| (text, data_type)),
                Expr::TypedString(typed) => {
                    string_text(&typed.value.value).map(|text| (text, &typed.data_type))
                }
                _ => None,
            };
            if let Some((literal, data_type)) = cast {
                let _at = self.diag.at(expr.span());
                let (sql_type, ..) = self.schema.resolve_type(data_type, self.dialect);
                self.check_input(&sql_type, literal);
            }
            ControlFlow::<()>::Continue(())
        });
    }

    pub(super) fn check_operator(&self, expr: &Expr, scope: &Scope) {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) {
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
                let common =
                    list.len() > 1 && !list.iter().all(|item| untyped_string(item).is_some());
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
            Expr::Like {
                expr,
                pattern,
                any: false,
                ..
            } => self.check_like(expr, pattern, "LIKE", scope),
            Expr::ILike {
                expr,
                pattern,
                any: false,
                ..
            } => self.check_like(expr, pattern, "ILIKE", scope),
            Expr::AnyOp {
                left,
                compare_op,
                right,
                ..
            }
            | Expr::AllOp {
                left,
                compare_op,
                right,
            } if is_comparison(compare_op) && !matches!(right.as_ref(), Expr::Subquery(_)) => {
                if reads_unknown(left) || reads_unknown(right) {
                    return;
                }
                let mark = self.diag.mark();
                let (Ok(l), Ok(array)) = (self.expr(left, scope), self.expr(right, scope));
                self.diag
                    .retain_since(mark, |rule| rule == Rule::RejectedQuery);
                let Some(element) = array.sql().and_then(array_element) else {
                    return;
                };
                if category(element) == Some(Category::Array) {
                    return;
                }
                let element = from_sql_type(element, self.dialect);
                self.check_operands((left, &l), compare_op, (right, &element));
            }
            _ => {}
        }
    }

    fn check_like(&self, text: &Expr, pattern: &Expr, op: &str, scope: &Scope) {
        if reads_unknown(text) || reads_unknown(pattern) {
            return;
        }
        let mark = self.diag.mark();
        let (Ok(l), Ok(r)) = (self.expr(text, scope), self.expr(pattern, scope));
        self.diag
            .retain_since(mark, |rule| rule == Rule::RejectedQuery);
        let name = |expr: &Expr, typed: &Typed| match untyped_string(expr) {
            Some(_) => Some("TEXT".to_string()),
            None => type_name(typed).map(str::to_string),
        };
        let (Some(l), Some(r)) = (name(text, &l), name(pattern, &r)) else {
            return;
        };
        let not_text = |name: &str| category(name).is_some_and(|c| c != Category::String);
        if not_text(&l) || not_text(&r) {
            self.no_operator(&l, op, &r);
        }
    }

    pub(super) fn check_limit(&self, query: &Query, scope: &Scope) {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) || !self.diag.enabled() {
            return;
        }
        let counts: Vec<(&str, &Expr)> = match &query.limit_clause {
            Some(LimitClause::LimitOffset { limit, offset, .. }) => limit
                .iter()
                .map(|limit| ("LIMIT", limit))
                .chain(offset.iter().map(|offset| ("OFFSET", &offset.value)))
                .collect(),
            Some(LimitClause::OffsetCommaLimit { .. }) | None => Vec::new(),
        };
        let fetched = query
            .fetch
            .as_ref()
            .and_then(|fetch| fetch.quantity.as_ref());
        for (clause, count) in counts.into_iter().chain(fetched.map(|q| ("FETCH", q))) {
            if let Some(text) = untyped_string(count) {
                self.check_input("BIGINT", text);
                continue;
            }
            if !matches!(count, Expr::Subquery(_)) && reads_unknown(count) {
                continue;
            }
            let mark = self.diag.mark();
            let Ok(typed) = self.expr(count, scope);
            self.diag
                .retain_since(mark, |rule| rule == Rule::RejectedQuery);
            let name = type_name(&typed)
                .filter(|name| category(name).is_some_and(|category| category != Category::Number));
            if let Some(name) = name {
                let message = format!(
                    "{} takes a bigint for {clause}, not {name}",
                    self.dialect.database()
                );
                self.diag.record(Rule::RejectedQuery, message);
            }
        }
    }
}
