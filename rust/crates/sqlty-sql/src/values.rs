use std::borrow::Cow;
use std::collections::BTreeSet;
use std::fmt::Write as _;
use std::ops::Deref;
use std::sync::Arc;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::InTarget;
use sqlparser::ast::{BinaryOperator, CastKind, Expr, Ident, Value as SqlValue, ValueWithSpan};

pub(crate) const MAX_VALUES: usize = 32;

const PREFIX: &str = "typing.Literal[";

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Value {
    Str(String),
    Int(i64),
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) enum Reliance {
    #[default]
    Nothing,
    Columns(Arc<[u32]>),
    Everything,
}

impl Reliance {
    pub(crate) fn on(column: u32) -> Self {
        Reliance::Columns(Arc::new([column]))
    }

    pub(crate) fn and(&self, other: &Reliance) -> Reliance {
        match (self, other) {
            (Reliance::Everything, _) | (_, Reliance::Everything) => Reliance::Everything,
            (Reliance::Nothing, only) | (only, Reliance::Nothing) => only.clone(),
            (Reliance::Columns(left), Reliance::Columns(right)) => {
                let all: BTreeSet<u32> = left.iter().chain(right.iter()).copied().collect();
                match all.len() {
                    0..=MAX_VALUES => Reliance::Columns(all.into_iter().collect()),
                    _ => Reliance::Everything,
                }
            }
        }
    }

    pub(crate) fn is_on(&self, lost: Option<&FxHashSet<u32>>) -> bool {
        match (self, lost) {
            (Reliance::Nothing, _) => false,
            (Reliance::Columns(own), Some(lost)) => own.iter().any(|column| lost.contains(column)),
            (Reliance::Everything, _) | (_, None) => true,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ValueSet {
    values: Arc<[Value]>,
    pub(crate) relies: Reliance,
    pub(crate) unchecked: Option<Arc<[Value]>>,
}

impl ValueSet {
    pub(crate) fn new(values: impl Into<Arc<[Value]>>, relies: Reliance) -> Self {
        ValueSet {
            values: values.into(),
            relies,
            unchecked: None,
        }
    }

    pub(crate) fn within(self, unchecked: Option<Arc<[Value]>>) -> Self {
        ValueSet { unchecked, ..self }
    }

    pub(crate) fn without_checks(&self) -> Option<&Arc<[Value]>> {
        match self.relies {
            Reliance::Nothing => self.unchecked.as_ref().or(Some(&self.values)),
            _ => self.unchecked.as_ref(),
        }
    }

    pub(crate) fn relying(self, on: &Reliance) -> Self {
        ValueSet {
            relies: self.relies.and(on),
            ..self
        }
    }
}

impl Deref for ValueSet {
    type Target = [Value];

    fn deref(&self) -> &[Value] {
        &self.values
    }
}

pub(crate) fn alike(values: &[Value]) -> Option<&Value> {
    let first = values.first()?;
    let same = |value| std::mem::discriminant(value) == std::mem::discriminant(first);
    values.iter().all(same).then_some(first)
}

pub(crate) fn render(values: &[Value]) -> Option<String> {
    alike(values)?;
    let mut out = String::from(PREFIX);
    for (at, value) in values.iter().enumerate() {
        out.push_str(if at == 0 { "" } else { ", " });
        match value {
            Value::Str(text) => quote(&mut out, text),
            Value::Int(number) => {
                let _ = write!(out, "{number}");
            }
        }
    }
    out.push(']');
    Some(out)
}

fn quote(out: &mut String, text: &str) {
    out.push('\'');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => {
                let _ = write!(out, "\\x{:02x}", c as u32 & 0xff);
            }
            c => out.push(c),
        }
    }
    out.push('\'');
}

pub(crate) fn parse(python_type: &str) -> Option<Vec<Value>> {
    let inner = python_type.strip_prefix(PREFIX)?.strip_suffix(']')?;
    let mut values = Vec::new();
    let mut chars = inner.chars().peekable();
    loop {
        match chars.peek()? {
            '\'' => {
                chars.next();
                let mut text = String::new();
                loop {
                    match chars.next()? {
                        '\'' => break,
                        '\\' => match chars.next()? {
                            'n' => text.push('\n'),
                            'r' => text.push('\r'),
                            't' => text.push('\t'),
                            'x' => {
                                let hex: String = chars.by_ref().take(2).collect();
                                text.push(char::from(u8::from_str_radix(&hex, 16).ok()?));
                            }
                            other => text.push(other),
                        },
                        c => text.push(c),
                    }
                }
                values.push(Value::Str(text));
            }
            _ => {
                let mut number = String::new();
                while let Some(c) = chars.peek().filter(|c| **c != ',') {
                    number.push(*c);
                    chars.next();
                }
                values.push(Value::Int(number.trim().parse().ok()?));
            }
        }
        match chars.next() {
            Some(',') => {
                while chars.peek() == Some(&' ') {
                    chars.next();
                }
            }
            end => return end.is_none().then_some(values),
        }
    }
}

pub(crate) fn base(python_type: &str) -> Option<&'static str> {
    if !python_type.starts_with(PREFIX) {
        return None;
    }
    Some(if python_type[PREFIX.len()..].starts_with(['\'', '"']) {
        "str"
    } else {
        "int"
    })
}

pub(crate) fn union(mut left: Vec<Value>, right: Vec<Value>) -> Vec<Value> {
    let mut seen: FxHashSet<Value> = left.iter().cloned().collect();
    for value in right {
        if seen.insert(value.clone()) {
            left.push(value);
        }
    }
    left
}

pub(crate) fn intersect(left: Vec<Value>, right: &[Value]) -> Vec<Value> {
    let right: FxHashSet<&Value> = right.iter().collect();
    left.into_iter().filter(|v| right.contains(v)).collect()
}

pub(crate) fn difference(left: &[Value], right: &[Value]) -> Vec<Value> {
    let right: FxHashSet<&Value> = right.iter().collect();
    left.iter()
        .filter(|v| !right.contains(v))
        .cloned()
        .collect()
}

pub(crate) fn excludes(allowed: &[Value], constants: &[Value]) -> bool {
    let (Some(first), false) = (allowed.first(), constants.is_empty()) else {
        return false;
    };
    let kind = std::mem::discriminant(first);
    let allowed: FxHashSet<&Value> = allowed.iter().collect();
    constants
        .iter()
        .all(|value| std::mem::discriminant(value) == kind && !allowed.contains(value))
}

pub(crate) fn unpadded(known: &[Value], constants: Vec<Value>) -> Vec<Value> {
    let trimmed = |value: &Value| match value {
        Value::Str(text) => Value::Str(text.trim_end_matches(' ').to_owned()),
        Value::Int(_) => value.clone(),
    };
    let stored: FxHashMap<Value, &Value> =
        known.iter().map(|value| (trimmed(value), value)).collect();
    constants
        .into_iter()
        .map(|value| {
            stored
                .get(&trimmed(&value))
                .map_or(value, |&known| known.clone())
        })
        .collect()
}

pub(crate) fn spell(values: &[Value], last: &str) -> String {
    let spelled: Vec<String> = values
        .iter()
        .map(|value| match value {
            Value::Str(text) => format!("'{}'", text.replace('\'', "''")),
            Value::Int(number) => number.to_string(),
        })
        .collect();
    match spelled.split_last() {
        Some((tail, init)) if !init.is_empty() => format!("{} {last} {tail}", init.join(", ")),
        _ => spelled.join(""),
    }
}

pub(crate) fn check_values(expr: &Expr, is_target: &dyn Fn(&Ident) -> bool) -> Option<Vec<Value>> {
    match expr {
        Expr::Nested(inner) => check_values(inner, is_target),
        Expr::Cast { expr: inner, .. } => check_values(inner, is_target),
        Expr::BinaryOp {
            left,
            op: BinaryOperator::And,
            right,
        } => match (
            check_values(left, is_target),
            check_values(right, is_target),
        ) {
            (Some(a), Some(b)) => Some(intersect(a, &b)),
            (a, b) => a.or(b),
        },
        Expr::BinaryOp {
            left,
            op: BinaryOperator::Or,
            right,
        } => {
            let arm = |arm: &Expr| {
                if is_null_test(arm, is_target) {
                    Some(Vec::new())
                } else {
                    check_values(arm, is_target)
                }
            };
            Some(union(arm(left)?, arm(right)?))
        }
        Expr::BinaryOp {
            left,
            op: BinaryOperator::Eq,
            right,
        } => {
            if is_column(left, is_target) {
                constant(right).map(|v| vec![v])
            } else if is_column(right, is_target) {
                constant(left).map(|v| vec![v])
            } else {
                None
            }
        }
        Expr::In {
            expr: column,
            target: InTarget::List(list),
            negated: false,
            ..
        } if is_column(column, is_target) => list
            .iter()
            .map(constant)
            .collect::<Option<Vec<_>>>()
            .map(|all| union(Vec::new(), all)),
        Expr::AnyOp {
            left,
            compare_op: BinaryOperator::Eq,
            right,
            ..
        } if is_column(left, is_target) => array_constants(right),
        _ => None,
    }
}

fn array_constants(expr: &Expr) -> Option<Vec<Value>> {
    match expr {
        Expr::Nested(inner) | Expr::Cast { expr: inner, .. } => array_constants(inner),
        Expr::Array(array) => array
            .elem
            .iter()
            .map(constant)
            .collect::<Option<Vec<_>>>()
            .map(|all| union(Vec::new(), all)),
        _ => None,
    }
}

pub(crate) fn rejects_null(expr: &Expr, is_target: &dyn Fn(&Ident) -> bool) -> bool {
    match expr {
        Expr::Nested(inner) => rejects_null(inner, is_target),
        Expr::IsNotNull(column) => is_column(column, is_target),
        Expr::BinaryOp {
            left,
            op: BinaryOperator::And,
            right,
        } => rejects_null(left, is_target) || rejects_null(right, is_target),
        _ => false,
    }
}

fn is_null_test(expr: &Expr, is_target: &dyn Fn(&Ident) -> bool) -> bool {
    match expr {
        Expr::Nested(inner) => is_null_test(inner, is_target),
        Expr::IsNull(column) => is_column(column, is_target),
        _ => false,
    }
}

fn is_column(expr: &Expr, is_target: &dyn Fn(&Ident) -> bool) -> bool {
    match expr {
        Expr::Identifier(ident) => is_target(ident),
        Expr::Nested(inner) | Expr::Cast { expr: inner, .. } => is_column(inner, is_target),
        Expr::CompoundIdentifier(parts) => parts.last().is_some_and(is_target),
        _ => false,
    }
}

pub(crate) fn number(expr: &Expr) -> Option<Cow<'_, str>> {
    match expr {
        Expr::Nested(inner) => number(inner),
        Expr::Value(ValueWithSpan {
            value: SqlValue::Number(number, _),
            ..
        }) => Some(Cow::Borrowed(number)),
        Expr::UnaryOp {
            op: sqlparser::ast::UnaryOperator::Minus,
            expr: inner,
        } => {
            let inner = number(inner)?;
            Some(match inner.strip_prefix('-') {
                Some(positive) => Cow::Owned(positive.to_string()),
                None => Cow::Owned(format!("-{inner}")),
            })
        }
        _ => None,
    }
}

pub(crate) fn constant(expr: &Expr) -> Option<Value> {
    match expr {
        Expr::Nested(inner) => constant(inner),
        Expr::Cast {
            kind: CastKind::DoubleColon | CastKind::Cast,
            expr: inner,
            ..
        } => constant(inner),
        Expr::Value(ValueWithSpan { value, .. }) => match value {
            SqlValue::SingleQuotedString(text) => Some(Value::Str(text.clone())),
            SqlValue::Number(number, _) => number.parse().ok().map(Value::Int),
            _ => None,
        },
        Expr::UnaryOp {
            op: sqlparser::ast::UnaryOperator::Minus,
            expr: inner,
        } => match (number(expr), constant(inner)) {
            (Some(number), _) => number.parse().ok().map(Value::Int),
            (None, Some(Value::Int(number))) => number.checked_neg().map(Value::Int),
            _ => None,
        },
        _ => None,
    }
}
