use std::rc::Rc;
use std::sync::Arc;

use sqlparser::ast::{BinaryOperator, Expr};

use crate::values::{self, Reliance, Value as Lit, ValueSet};

use super::dialect::SqlDialect;
use super::inference::{
    category, mysql_numeric_rank, numeric_rank, operand, sqlite_numeric_rank, Category, Operand,
    RuleType, COMMON_TYPE, COMPARED_TYPE, RANKED,
};
use super::operand_types::type_name;
use super::python_type;
use super::sql_type::{array_element, type_base};
use super::typed::Typed;
use super::DECIMAL;

pub(super) fn constant(value: Lit) -> Typed {
    Typed::of_values(ValueSet::new([value], Reliance::Nothing), None).unwrap_or(Typed::UNKNOWN)
}

pub(super) fn python_kind(typed: &Typed) -> Option<&str> {
    let python = typed.python()?;
    Some(values::base(python).unwrap_or(python))
}

pub(super) fn strip(typed: Typed, dialect: SqlDialect) -> Typed {
    let Some(kind) = typed.python().and_then(values::base) else {
        return Typed {
            values: None,
            null: false,
            ..typed
        };
    };
    match typed.sql {
        None => Typed::python_only(kind),
        Some(sql_type) => Typed {
            python: python_type(&sql_type, dialect).map(Rc::from),
            sql: Some(sql_type),
            ..Typed::UNKNOWN
        },
    }
}

pub(super) fn merge(left: &Typed, right: &Typed, dialect: SqlDialect) -> Option<Option<Typed>> {
    if left.values.is_none() && right.values.is_none() {
        return None;
    }
    let plain = common_type(
        strip(left.clone(), dialect),
        strip(right.clone(), dialect),
        dialect,
    );
    let Some(plain) = plain else {
        return Some(None);
    };
    if let (Some(a), Some(b)) = (&left.values, &right.values) {
        let enum_type = plain.python.is_none() && plain.sql.is_some();
        let all = |a: &[Lit], b: &[Lit]| {
            Some(values::union(a.to_vec(), b.to_vec()))
                .filter(|all| enum_type || all.len() <= values::MAX_VALUES)
        };
        if let Some(set) = all(a, b) {
            let unchecked = a.without_checks().zip(b.without_checks());
            let unchecked = unchecked.and_then(|(a, b)| all(a, b)).map(Arc::from);
            let set = ValueSet::new(set, a.relies.and(&b.relies)).within(unchecked);
            if let Some(typed) = Typed::of_values(set, plain.sql.clone()) {
                return Some(Some(typed));
            }
        }
    }
    Some(Some(plain))
}

pub(super) fn rule_type(typed: &Typed) -> Option<&str> {
    operand_type(typed).or_else(|| (python_kind(typed) == Some("str")).then_some("TEXT"))
}

pub(super) fn operand_type(typed: &Typed) -> Option<&str> {
    match (typed.sql(), python_kind(typed)) {
        (Some(sql_type), _) => Some(type_base(sql_type)),
        (None, Some("int")) => Some("INT"),
        (None, Some("float")) => Some("DOUBLE"),
        (None, Some(DECIMAL)) => Some("DECIMAL"),
        _ => None,
    }
}

pub(super) fn is_text(typed: &Typed) -> bool {
    match &typed.sql {
        Some(sql_type) => matches!(type_base(sql_type), "TEXT" | "VARCHAR" | "CHAR"),
        None => python_kind(typed) == Some("str"),
    }
}

pub(super) fn mysql_date_add(
    op: &BinaryOperator,
    (left, left_typed): (&Expr, &Typed),
    (right, right_typed): (&Expr, &Typed),
) -> Option<&'static str> {
    use sqlparser::ast::DateTimeField::{
        Day, Days, Hour, Hours, Microsecond, Microseconds, Minute, Minutes, Month, Months, Quarter,
        Second, Seconds, Week, Weeks, Year, Years,
    };
    let (date, interval) = match (left, right) {
        (_, Expr::Interval(interval)) => (left_typed, interval),
        (Expr::Interval(interval), _) if *op == BinaryOperator::Plus => (right_typed, interval),
        _ => return None,
    };
    let whole_days = interval.last_field.is_none()
        && matches!(
            interval.leading_field,
            Some(Year | Years | Quarter | Month | Months | Week(_) | Weeks | Day | Days)
        );
    let time_only = matches!(
        interval.leading_field,
        Some(Hour | Hours | Minute | Minutes | Second | Seconds | Microsecond | Microseconds)
    );
    mysql_date_shift(date, whole_days, time_only)
}

pub(super) fn mysql_date_shift(
    date: &Typed,
    whole_days: bool,
    time_only: bool,
) -> Option<&'static str> {
    if is_text(date) {
        return Some("TEXT");
    }
    match operand_type(date)? {
        "DATE" if whole_days => Some("DATE"),
        "TIME" if time_only => Some("TIME"),
        "DATE" | "DATETIME" | "TIMESTAMP" | "TIME" => Some("DATETIME"),
        _ => None,
    }
}

pub(super) fn is_arithmetic(op: &BinaryOperator) -> bool {
    use BinaryOperator::*;
    matches!(op, Plus | Minus | Multiply | Divide | Modulo)
}

pub(super) fn common_type(left: Typed, right: Typed, dialect: SqlDialect) -> Option<Typed> {
    if right == Typed::UNKNOWN || left == right {
        return Some(left);
    }
    if left == Typed::UNKNOWN || left.null {
        return Some(right);
    }
    if right.null {
        return Some(left);
    }
    if let Some(merged) = merge(&left, &right, dialect) {
        return merged;
    }
    if matches!(dialect, SqlDialect::Postgres(_)) {
        match (is_unknown_literal(&left), is_unknown_literal(&right)) {
            (true, false) => return Some(right),
            (false, true) => return Some(left),
            _ => {}
        }
    }
    let widens = |literal: &Typed, other: &Typed| {
        literal.sql.is_none()
            && python_kind(literal) == Some("int")
            && match dialect {
                SqlDialect::MySql(_) => operand_type(other) == Some("UBIGINT"),
                _ => false,
            }
    };
    if !widens(&left, &right) && !widens(&right, &left) {
        if left.sql.is_none() && left.python == right.python {
            return Some(right);
        }
        if right.sql.is_none() && left.python == right.python {
            return Some(left);
        }
    }
    if dialect == SqlDialect::Sqlite {
        if let Some(union) = sqlite_union(&left, &right) {
            return Some(union);
        }
    }
    if let (Some(x), Some(y)) = (
        left.sql().and_then(array_element),
        right.sql().and_then(array_element),
    ) {
        let elem = |ty: &str| Typed::of_sql(ty, dialect);
        let elem = common_type(elem(x), elem(y), dialect)?.sql?;
        return Some(Typed::of_sql(&format!("ARRAY<{elem}>"), dialect));
    }
    if dialect == SqlDialect::Sqlite {
        if let Some(named) = named_integer(&left, &right) {
            return Some(named.clone());
        }
    }
    let operands = (relation_operand(&left), relation_operand(&right));
    let result = COMMON_TYPE.related(dialect, operands.0, operands.1)?;
    Some(ruled(result, left, right, dialect))
}

fn relation_operand(typed: &Typed) -> Option<Operand> {
    match (typed.sql(), python_kind(typed)) {
        (None, Some("bool")) => operand(Some("BOOLEAN")),
        _ => operand(rule_type(typed)),
    }
}

fn promotion_rank(typed: &Typed, dialect: SqlDialect) -> Option<usize> {
    match dialect {
        SqlDialect::MySql(_) => mysql_numeric_rank(rule_type(typed)?),
        SqlDialect::Sqlite => sqlite_numeric_rank(rule_type(typed)?),
        _ => numeric_rank(operand_type(typed)?),
    }
}

pub(super) fn ruled(result: RuleType, left: Typed, right: Typed, dialect: SqlDialect) -> Typed {
    let rank = |typed: &Typed| promotion_rank(typed, dialect);
    let ranked = |rank: Option<usize>| {
        let sql = rank.and_then(|rank| RANKED.get(rank));
        sql.map_or(Typed::UNKNOWN, |sql| Typed::of_sql(sql, dialect))
    };
    let promoted = || Some(rank(&left)?.max(rank(&right)?));
    match result {
        RuleType::Sql(name) => Typed::of_sql(name, dialect),
        RuleType::Any => Typed::python_only("typing.Any"),
        RuleType::Unknown => Typed::UNKNOWN,
        RuleType::Promote => ranked(promoted()),
        RuleType::PromoteToDecimal => ranked(
            promoted()
                .max(numeric_rank("DECIMAL"))
                .filter(|_| promoted().is_some()),
        ),
        RuleType::PromoteLeft => ranked(rank(&left)),
        RuleType::Left => left,
        RuleType::Right => right,
        RuleType::Common => common_type(left, right, dialect).unwrap_or(Typed::UNKNOWN),
        RuleType::Appended => {
            let (left, right) = (as_array(left, dialect), as_array(right, dialect));
            common_type(left, right, dialect).unwrap_or(Typed::UNKNOWN)
        }
    }
}

fn as_array(typed: Typed, dialect: SqlDialect) -> Typed {
    match typed.sql() {
        Some(sql) if array_element(sql).is_none() => {
            Typed::of_sql(&format!("ARRAY<{sql}>"), dialect)
        }
        Some(_) => typed,
        None => Typed::UNKNOWN,
    }
}

fn named_integer<'a>(left: &'a Typed, right: &'a Typed) -> Option<&'a Typed> {
    let int = |typed: &Typed| python_kind(typed) == Some("int");
    let ranked = |typed: &Typed| operand_type(typed).and_then(numeric_rank).is_some();
    match (int(left) && int(right), ranked(left), ranked(right)) {
        (true, true, false) => Some(right),
        (true, false, true) => Some(left),
        _ => None,
    }
}

fn sqlite_union(left: &Typed, right: &Typed) -> Option<Typed> {
    const NUMBERS: [&str; 4] = ["int", "float", "decimal.Decimal", "bool"];
    let (x, y) = (left.python()?, right.python()?);
    let numeric = |python: &str| python.split(" | ").all(|kind| NUMBERS.contains(&kind));
    if x == y || (numeric(x) && numeric(y)) {
        return None;
    }
    let mut union: Vec<&str> = x.split(" | ").collect();
    for kind in y.split(" | ") {
        if !union.contains(&kind) {
            union.push(kind);
        }
    }
    Some(Typed::python_only(&union.join(" | ")))
}

pub(super) fn is_unknown_literal(typed: &Typed) -> bool {
    typed.sql.is_none() && python_kind(typed) == Some("str")
}

pub(super) fn common_of(
    types: impl IntoIterator<Item = Typed>,
    dialect: SqlDialect,
) -> Option<Typed> {
    let mut opaque = false;
    let common = types.into_iter().try_fold(Typed::UNKNOWN, |acc, typed| {
        opaque |= !typed.is_known() && !typed.null;
        common_type(acc, typed, dialect)
    })?;
    Some(match (opaque, common.null) {
        (true, true) => Typed::UNKNOWN,
        (true, false) => strip(common, dialect),
        (false, _) => settled(common, dialect),
    })
}

fn is_untyped(typed: &Typed) -> bool {
    typed.null || is_unknown_literal(typed)
}

pub(super) fn settled(typed: Typed, dialect: SqlDialect) -> Typed {
    match dialect {
        SqlDialect::POSTGRES if is_untyped(&typed) => Typed {
            python: typed.python.or_else(|| Some(Rc::from("str"))),
            sql: Some(Rc::from("TEXT")),
            values: typed.values,
            null: false,
        },
        _ if typed.null => Typed::UNKNOWN,
        _ => typed,
    }
}

pub(super) fn compared(first: Typed, second: &Typed, dialect: SqlDialect) -> Typed {
    if *second == Typed::UNKNOWN {
        return if first.null { Typed::UNKNOWN } else { first };
    }
    if is_untyped(&first) {
        let varying = second.sql().map(type_base) != Some("CHAR");
        return match is_untyped(second) || (is_text(second) && varying) {
            true => settled(first, dialect),
            false => compared(strip(second.clone(), dialect), second, dialect),
        };
    }
    let other = relation_operand(second).filter(|_| !is_untyped(second));
    match COMPARED_TYPE.related(dialect, relation_operand(&first), other) {
        Some(RuleType::Sql(sql)) if is_text(&first) => Typed {
            sql: Some(Rc::from(sql)),
            ..first
        },
        Some(RuleType::Sql(sql)) => Typed::of_sql(sql, dialect),
        _ => first,
    }
}

pub(super) fn unmatched(types: &[Typed]) -> Option<(&str, &str)> {
    let moment = |category| match category {
        Category::Time => Category::Date,
        other => other,
    };
    let known = |typed| {
        let name = type_base(type_name(typed)?);
        Some((moment(category(name)?), name))
    };
    let mut known = types.iter().filter_map(known);
    let (first, name) = known.next()?;
    let (_, other) = known.find(|(category, _)| *category != first)?;
    Some((name, other))
}
