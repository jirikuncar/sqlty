use std::cell::OnceCell;
use std::ops::ControlFlow;

use rustc_hash::FxHashSet;
use sqlparser::ast::{BinaryOperator, Expr, InTarget, LimitClause, Query, Value, Visit, Visitor};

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
pub(super) enum Category {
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

pub(super) fn type_name(typed: &Typed) -> Option<&str> {
    match typed.sql() {
        Some(sql) => Some(sql),
        None if python_kind(typed) == Some("bool") => Some("BOOLEAN"),
        None => operand_type(typed),
    }
}

pub(super) fn category(name: &str) -> Option<Category> {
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

pub(super) fn reads_unknown(expr: &Expr) -> bool {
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
        if is_unknown(expr) {
            *self.0 = true;
            return ControlFlow::Break(());
        }
        ControlFlow::Continue(())
    }
}

pub(super) struct Unknowns<'e> {
    root: &'e Expr,
    found: OnceCell<FxHashSet<*const Expr>>,
}

impl<'e> Unknowns<'e> {
    pub(super) fn under(root: &'e Expr) -> Self {
        let found = OnceCell::new();
        Unknowns { root, found }
    }

    fn known(&self, left: &Expr, right: &Expr) -> bool {
        let found = self.found.get_or_init(|| {
            let mut marks = UnknownMarks::default();
            let _ = self.root.visit(&mut marks);
            marks.found
        });
        ![left, right]
            .iter()
            .any(|expr| found.contains(&std::ptr::from_ref(*expr)))
    }
}

#[derive(Default)]
struct UnknownMarks {
    open: Vec<*const Expr>,
    found: FxHashSet<*const Expr>,
}

impl UnknownMarks {
    fn mark(&mut self) {
        for &expr in self.open.iter().rev() {
            if !self.found.insert(expr) {
                break;
            }
        }
    }
}

impl Visitor for UnknownMarks {
    type Break = ();

    fn pre_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        self.mark();
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        self.open.push(expr);
        if is_unknown(expr) {
            self.mark();
        }
        ControlFlow::Continue(())
    }

    fn post_visit_expr(&mut self, _expr: &Expr) -> ControlFlow<()> {
        self.open.pop();
        ControlFlow::Continue(())
    }
}

fn is_unknown(expr: &Expr) -> bool {
    matches!(expr, Expr::Value(value) if matches!(value.value, Value::Null | Value::Placeholder(_)))
}

pub(super) fn untyped_string(expr: &Expr) -> Option<&str> {
    match expr {
        Expr::Nested(inner) => untyped_string(inner),
        Expr::Value(value) => string_text(&value.value),
        _ => None,
    }
}

pub(super) fn string_text(value: &Value) -> Option<&str> {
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
        known: impl Fn() -> bool,
    ) {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) || !self.diag.enabled() {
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
                if !known() || self.check_input(sql, text) {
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
        if !known() {
            return;
        }
        if !has_operator(op, lc, rc) {
            return self.no_operator(l, op, r);
        }
        let compares = !is_arithmetic(op) && lc == rc;
        if let Some(accepted) = self.accepted.as_ref().filter(|_| compares) {
            accepted.operand(left.0);
            accepted.operand(right.0);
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

    pub(super) fn check_operator(&self, expr: &Expr, scope: &Scope, unknowns: &Unknowns) {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) {
            return;
        }
        let compared = |left: &Expr, right: &Expr, op: &BinaryOperator| {
            if !unknowns.known(left, right) {
                return;
            }
            let mark = self.diag.mark();
            let (Ok(l), Ok(r)) = (self.expr(left, scope), self.expr(right, scope));
            self.diag
                .retain_since(mark, |rule| rule == Rule::RejectedQuery);
            self.check_operands((left, &l), op, (right, &r), || true);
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
            } if unknowns.known(expr, pattern) => self.check_like(expr, pattern, "LIKE", scope),
            Expr::ILike {
                expr,
                pattern,
                any: false,
                ..
            } if unknowns.known(expr, pattern) => self.check_like(expr, pattern, "ILIKE", scope),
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
                if !unknowns.known(left, right) {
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
                self.check_operands((left, &l), compare_op, (right, &element), || true);
            }
            _ => {}
        }
    }

    fn check_like(&self, text: &Expr, pattern: &Expr, op: &str, scope: &Scope) {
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
            if self.check_counted_columns(clause, count) {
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
