//! Literal value sets: the values a column or expression can take, as `typing.Literal[...]`.
//!
//! A set travels inside the Python type string (`typing.Literal['a', 'b']`), next to the
//! SQL type, so views, CTEs and subqueries carry it without extra state. This module
//! renders and parses those strings and reads the sets `CHECK` constraints give.
//!
//! A set is always a superset of what the expression can take: a `CHECK` that is not a
//! plain list of constants gives no set, and a set that would exceed [`MAX_VALUES`] is
//! dropped in favour of the plain `str` or `int`.

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::InTarget;
use sqlparser::ast::{BinaryOperator, CastKind, Expr, Ident, Value as SqlValue, ValueWithSpan};

/// The most values a derived set (a `CHECK` list, a `CASE`, a `UNION`) may hold before it
/// widens to `str` or `int`. An enum keeps all its labels.
pub(crate) const MAX_VALUES: usize = 32;

const PREFIX: &str = "typing.Literal[";

/// One member of a set; a set holds only one kind.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Value {
    Str(String),
    Int(i64),
}

/// `values` as a `typing.Literal`; `None` when there are none or they mix strings and
/// integers.
pub(crate) fn render(values: &[Value]) -> Option<String> {
    let first = values.first()?;
    if values
        .iter()
        .any(|v| std::mem::discriminant(v) != std::mem::discriminant(first))
    {
        return None;
    }
    let items: Vec<String> = values
        .iter()
        .map(|value| match value {
            Value::Str(text) => quote(text),
            Value::Int(number) => number.to_string(),
        })
        .collect();
    Some(format!("{PREFIX}{}]", items.join(", ")))
}

fn quote(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('\'');
    for ch in text.chars() {
        match ch {
            '\\' => out.push_str("\\\\"),
            '\'' => out.push_str("\\'"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if c.is_control() => out.push_str(&format!("\\x{:02x}", c as u32 & 0xff)),
            c => out.push(c),
        }
    }
    out.push('\'');
    out
}

/// The values of a `typing.Literal[...]` type string; `None` for any other type.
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
            None => return Some(values),
            Some(',') => {
                while chars.peek() == Some(&' ') {
                    chars.next();
                }
            }
            Some(_) => return None,
        }
    }
}

/// The Python type a `Literal` of `python_type` is a subtype of: `str` or `int`.
pub(crate) fn base(python_type: &str) -> Option<&'static str> {
    if !python_type.starts_with(PREFIX) {
        return None;
    }
    Some(if python_type[PREFIX.len()..].starts_with('\'') {
        "str"
    } else {
        "int"
    })
}

/// The members of both sets, in first-seen order.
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

/// `left` without the values of `right`.
pub(crate) fn difference(left: &[Value], right: &[Value]) -> Vec<Value> {
    let right: FxHashSet<&Value> = right.iter().collect();
    left.iter()
        .filter(|v| !right.contains(v))
        .cloned()
        .collect()
}

/// Whether a column of the values `allowed` never equals any of `constants`. Only a
/// constant of their kind is judged: PostgreSQL reads `'1'` as the integer 1.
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

/// Each of `constants` as the value of `known` it equals when trailing spaces are ignored,
/// as PostgreSQL compares `CHAR(n)`: `'a'` is the stored `'a '`.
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

/// `values` as SQL constants for a message, the last joined with `last`: `'a', 'b' or 'c'`.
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

/// The values `expr` (a `CHECK` condition) limits the column `is_target` recognizes to.
///
/// Reads `col IN ('a', 'b')`, `col = 'a'`, `col = ANY (ARRAY['a', 'b'])` (also with the
/// casts `pg_dump` adds), `OR` of those (a `col IS NULL` arm adds nothing: NULL passes
/// every `CHECK`) and `AND` (the conditions it does not understand are ignored, which
/// keeps the set a superset). Anything else gives `None`.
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

/// A string or integer constant, possibly cast (`'a'::text`).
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
        } => match constant(inner)? {
            Value::Int(number) => number.checked_neg().map(Value::Int),
            Value::Str(_) => None,
        },
        _ => None,
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use sqlparser::dialect::PostgreSqlDialect;
    use sqlparser::parser::Parser;

    fn strs(items: &[&str]) -> Vec<Value> {
        items.iter().map(|s| Value::Str((*s).to_string())).collect()
    }

    #[test]
    fn set_operations_on_large_sets_take_linear_time() {
        let many: Vec<Value> = (0..100_000).map(Value::Int).collect();
        assert_eq!(union(many.clone(), many.clone()), many);
        assert_eq!(intersect(many.clone(), &many), many);
        assert!(difference(&many, &many).is_empty());
        assert_eq!(difference(&many, &many[1..]), [Value::Int(0)]);
    }

    fn check(sql: &str) -> Option<Vec<Value>> {
        let expr = Parser::new(&PostgreSqlDialect {})
            .try_with_sql(sql)
            .unwrap()
            .parse_expr()
            .unwrap();
        check_values(&expr, &|ident| ident.value.eq_ignore_ascii_case("status"))
    }

    #[test]
    fn render_and_parse_round_trip() {
        let values = vec![
            Value::Str("it's".into()),
            Value::Str("a\\b".into()),
            Value::Str("line\nbreak".into()),
        ];
        let text = render(&values).unwrap();
        assert_eq!(parse(&text), Some(values));
    }

    #[test]
    fn render_integers_and_mixed_sets() {
        assert_eq!(
            render(&[Value::Int(1), Value::Int(-2)]).as_deref(),
            Some("typing.Literal[1, -2]")
        );
        assert_eq!(render(&[Value::Int(1), Value::Str("a".into())]), None);
    }

    #[test]
    fn parse_ignores_other_types() {
        assert_eq!(parse("str"), None);
        assert_eq!(parse("list[typing.Literal['a']]"), None);
        assert_eq!(base("typing.Literal[1]"), Some("int"));
        assert_eq!(base("typing.Literal['1']"), Some("str"));
    }

    #[test]
    fn check_in_list_and_any_array() {
        assert_eq!(check("status IN ('a', 'b')"), Some(strs(&["a", "b"])));
        assert_eq!(
            check("(status)::text = ANY ((ARRAY['a'::text, 'b'::text])::text[])"),
            Some(strs(&["a", "b"]))
        );
    }

    #[test]
    fn check_in_list_drops_duplicates() {
        assert_eq!(check("status IN ('a', 'b', 'a')"), Some(strs(&["a", "b"])));
        assert_eq!(check("status = ANY (ARRAY['a', 'a'])"), Some(strs(&["a"])));
    }

    #[test]
    fn check_or_and_null_arm() {
        assert_eq!(
            check("status = 'a' OR status = 'b' OR status IS NULL"),
            Some(strs(&["a", "b"]))
        );
        assert_eq!(check("status = 'a' OR length(status) > 3"), None);
    }

    #[test]
    fn check_and_keeps_what_it_understands() {
        assert_eq!(
            check("status IN ('a', 'b', 'c') AND status <> ''"),
            Some(strs(&["a", "b", "c"]))
        );
        assert_eq!(
            check("status IN ('a', 'b') AND status IN ('b', 'c')"),
            Some(strs(&["b"]))
        );
        assert_eq!(check("status NOT IN ('a')"), None);
    }

    #[test]
    fn rarer_values_and_checks() {
        let values = strs(&["a\rb", "c\td", "\u{1}"]);
        assert_eq!(parse(&render(&values).unwrap()), Some(values));
        assert_eq!(parse("typing.Literal['a' 'b']"), None);
        assert_eq!(check("CAST(status = 'a' AS boolean)"), Some(strs(&["a"])));
        assert_eq!(check("'a' = t.status"), Some(strs(&["a"])));
        assert_eq!(
            check("status = 'a' OR (status IS NULL)"),
            Some(strs(&["a"]))
        );
        assert_eq!(check("status = ANY ($1)"), None);
        assert_eq!(check("status = -'a'"), None);
    }
}
