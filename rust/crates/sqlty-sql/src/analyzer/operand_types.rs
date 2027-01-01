use std::borrow::Cow;
use std::cell::{Cell, OnceCell, RefCell};
use std::ops::ControlFlow;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{BinaryOperator, Expr, InTarget, LimitClause, Query, Value, Visit, Visitor};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::expr::from_sql_type;
use super::inference::{self, Category};
use super::sources::Scope;
use super::sql_type::{array_element, type_base};
use super::type_algebra::{is_arithmetic, operand_type, python_kind};
use super::typed::Typed;
use crate::diagnostics::Rule;
use crate::pg_input::rejected;

pub(super) fn type_name(typed: &Typed) -> Option<&str> {
    match typed.sql() {
        Some(sql) => Some(sql),
        None if python_kind(typed) == Some("bool") => Some("BOOLEAN"),
        None => operand_type(typed),
    }
}

pub(super) fn category(name: &str) -> Option<Category> {
    inference::category(type_base(name))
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
    !unknown_under(expr).is_empty()
}

#[derive(Default)]
pub(super) struct UnknownReads {
    clock: Cell<usize>,
    seen: RefCell<FxHashMap<*const Expr, (usize, bool)>>,
}

impl UnknownReads {
    pub(super) fn start(&self) -> usize {
        self.clock.set(self.clock.get() + 1);
        self.clock.get()
    }

    #[recursive::recursive]
    pub(super) fn within(&self, expr: &Expr, since: usize) -> bool {
        let key = std::ptr::from_ref(expr);
        let seen = self.seen.borrow().get(&key).copied();
        if let Some((_, reads)) = seen.filter(|(at, _)| *at >= since) {
            return reads;
        }
        let reads = match expr {
            Expr::Nested(inner) => self.within(inner, since),
            Expr::BinaryOp { left, right, .. } => {
                self.within(left, since) || self.within(right, since)
            }
            _ => reads_unknown(expr),
        };
        let now = self.clock.get();
        self.seen.borrow_mut().insert(key, (now, reads));
        reads
    }
}

fn unknown_under(root: &Expr) -> FxHashSet<*const Expr> {
    let mut marks = UnknownMarks::default();
    let _ = root.visit(&mut marks);
    marks.found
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
        let found = self.found.get_or_init(|| unknown_under(self.root));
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
    matches!(expr, Expr::Value(value) if matches!(value.value, Value::Placeholder(_)))
}

fn invalid_input<'t>(sql: &'t str, text: &str) -> Option<Cow<'t, str>> {
    rejected(sql, text).filter(|_| !holds_client_syntax(text))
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
                if let Some(name) = invalid_input(sql, text) {
                    if known() {
                        self.reject_input(&name, text);
                    }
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
            if known() {
                self.no_operator(l, op, r);
            }
            return;
        }
        let compares = !is_arithmetic(op) && lc == rc;
        if let Some(accepted) = (self.accepted.as_ref()).filter(|_| compares && known()) {
            accepted.operand(left.0);
            accepted.operand(right.0);
        }
    }

    fn no_operator(&self, l: &str, op: impl std::fmt::Display, r: &str) {
        let message = format!("{} has no operator {l} {op} {r}", self.dialect.database());
        self.diag.record(Rule::RejectedQuery, message);
    }

    pub(super) fn check_input(&self, sql: &str, text: &str) -> bool {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) {
            return false;
        }
        let invalid = invalid_input(sql, text);
        if let Some(name) = &invalid {
            self.reject_input(name, text);
        }
        invalid.is_some()
    }

    fn reject_input(&self, name: &str, text: &str) {
        let message = format!("`'{text}'` is not valid input for PostgreSQL `{name}`");
        self.diag.record(Rule::RejectedQuery, message);
    }

    pub(super) fn check_operator(&self, expr: &Expr, scope: &Scope, unknowns: &Unknowns) {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) {
            return;
        }
        let compared = |left: &Expr, right: &Expr, op: &BinaryOperator| {
            if !unknowns.known(left, right) {
                return;
            }
            let (l, r) = self.operand_types(left, right, scope);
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
                expr: text,
                pattern,
                any: false,
                ..
            }
            | Expr::ILike {
                expr: text,
                pattern,
                any: false,
                ..
            } if unknowns.known(text, pattern) => {
                let folds_case = matches!(expr, Expr::ILike { .. });
                let op = if folds_case { "ILIKE" } else { "LIKE" };
                self.check_like(text, pattern, op, scope);
            }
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
                let (l, array) = self.operand_types(left, right, scope);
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

    fn operand_types(&self, left: &Expr, right: &Expr, scope: &Scope) -> (Typed, Typed) {
        let mark = self.diag.mark();
        let (Ok(l), Ok(r)) = (self.expr(left, scope), self.expr(right, scope));
        self.diag
            .retain_since(mark, |rule| rule == Rule::RejectedQuery);
        (l, r)
    }

    fn check_like(&self, text: &Expr, pattern: &Expr, op: &str, scope: &Scope) {
        let (l, r) = self.operand_types(text, pattern, scope);
        let name = |expr: &Expr, typed: &Typed| match untyped_string(expr) {
            Some(_) => Some("TEXT".to_string()),
            None => type_name(typed).map(str::to_string),
        };
        let (Some(l), Some(r)) = (name(text, &l), name(pattern, &r)) else {
            return;
        };
        let binary = |expr: &Expr, name: &str| {
            untyped_string(expr).is_some() || category(name) == Some(Category::Bytes)
        };
        if op == "LIKE" && binary(text, &l) && binary(pattern, &r) {
            return;
        }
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
