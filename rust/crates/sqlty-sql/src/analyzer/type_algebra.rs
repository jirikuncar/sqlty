use std::sync::Arc;

use sqlparser::ast::{BinaryOperator, Expr};

use crate::values::{self, Reliance, Value as Lit, ValueSet};

use super::dialect::SqlDialect;
use super::inference::{
    category, mysql_numeric_rank, numeric_rank, sqlite_numeric_rank, Category, Operand, RuleType,
    TypeName, COMMON_TYPE, COMPARED_TYPE, RANKED,
};
use super::kind::Kind;
use super::operand_types::type_name;
use super::sql_type::{array_element, union_members};
use super::typed::{Host, Member, Ty, Typed};

pub(super) fn constant(value: Lit) -> Typed {
    let set = ValueSet::new([value], Reliance::Nothing);
    Typed::of_values(set, Ty::Unknown).unwrap_or(Typed::UNKNOWN)
}

pub(super) fn strip(typed: Typed) -> Typed {
    let Typed { ty, host, .. } = typed;
    Typed {
        ty: match ty {
            Ty::Null => Ty::Unknown,
            ty => ty,
        },
        host: match host {
            Host::OfValues => Host::OfType,
            Host::Declared(python) if is_literal(&python) => Host::OfType,
            host => host,
        },
        values: None,
    }
}

fn is_literal(python: &str) -> bool {
    values::base(python).is_some() && union_members(python).len() == 1
}

pub(super) fn merge(left: &Typed, right: &Typed, dialect: SqlDialect) -> Option<Option<Typed>> {
    if left.values.is_none() && right.values.is_none() {
        return None;
    }
    let plain = common_type(strip(left.clone()), strip(right.clone()), dialect);
    let Some(plain) = plain else {
        return Some(None);
    };
    if let (Some(a), Some(b)) = (&left.values, &right.values) {
        let enum_type = !plain.is_known() && plain.sql().is_some();
        let all = |a: &[Lit], b: &[Lit]| {
            Some(values::union(a.to_vec(), b.to_vec()))
                .filter(|all| enum_type || all.len() <= values::MAX_VALUES)
        };
        if let Some(set) = all(a, b) {
            let unchecked = a.without_checks().zip(b.without_checks());
            let unchecked = unchecked.and_then(|(a, b)| all(a, b)).map(Arc::from);
            let set = ValueSet::new(set, a.relies.and(&b.relies)).within(unchecked);
            if let Some(typed) = Typed::of_values(set, plain.ty.clone()) {
                return Some(Some(typed));
            }
        }
    }
    Some(Some(plain))
}

pub(super) fn rule_type(typed: &Typed) -> Option<TypeName> {
    operand_type(typed).or_else(|| (typed.kind() == Some(Kind::Text)).then_some(TypeName::Text))
}

pub(super) fn rule_text(typed: &Typed) -> Option<&str> {
    typed.sql().or_else(|| rule_type(typed)?.text())
}

pub(super) fn operand_type(typed: &Typed) -> Option<TypeName> {
    typed.name().or_else(|| match typed.kind()? {
        Kind::Integer => Some(TypeName::Int),
        Kind::Float => Some(TypeName::Double),
        Kind::Decimal => Some(TypeName::Decimal),
        _ => None,
    })
}

pub(super) fn rule_operand(typed: &Typed) -> Option<Operand> {
    typed
        .operand()
        .or_else(|| rule_type(typed).map(TypeName::operand))
}

pub(super) fn is_text(typed: &Typed) -> bool {
    matches!(
        rule_type(typed),
        Some(TypeName::Text | TypeName::Varchar | TypeName::Char)
    )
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
        TypeName::Date if whole_days => Some("DATE"),
        TypeName::Time if time_only => Some("TIME"),
        TypeName::Date | TypeName::Datetime | TypeName::Timestamp | TypeName::Time => {
            Some("DATETIME")
        }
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
    if left == Typed::UNKNOWN || left.is_null() {
        return Some(right);
    }
    if right.is_null() {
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
        literal.ty == Ty::Constant(Kind::Integer)
            && matches!(dialect, SqlDialect::MySql(_))
            && operand_type(other) == Some(TypeName::Ubigint)
    };
    if !widens(&left, &right) && !widens(&right, &left) {
        if is_open(&left) && left.members() == right.members() {
            return Some(right);
        }
        if is_open(&right) && left.members() == right.members() {
            return Some(left);
        }
    }
    if dialect == SqlDialect::Sqlite {
        if let Some(union) = sqlite_union(&left, &right) {
            return Some(beside_override(union, left, right));
        }
    }
    if let (Some(x), Some(y)) = (
        left.sql().and_then(array_element),
        right.sql().and_then(array_element),
    ) {
        let elem = |ty: &str| Typed::of_sql(ty, dialect);
        let elem = common_type(elem(x), elem(y), dialect)?;
        return Some(Typed::of_sql(&format!("ARRAY<{}>", elem.sql()?), dialect));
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
    match typed.ty {
        Ty::Constant(Kind::Boolean) => Some(TypeName::Boolean.operand()),
        _ => rule_type(typed).map(TypeName::operand),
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
        RuleType::Any => Typed::constant(Kind::Any),
        RuleType::Unknown => Typed::UNKNOWN,
        RuleType::Promote => ranked(promoted()),
        RuleType::PromoteToDecimal => ranked(
            promoted()
                .max(numeric_rank(TypeName::Decimal))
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
    let int = |typed: &Typed| typed.kind() == Some(Kind::Integer);
    let ranked = |typed: &Typed| operand_type(typed).and_then(numeric_rank).is_some();
    match (int(left) && int(right), ranked(left), ranked(right)) {
        (true, true, false) if right.is_declared() => Some(left),
        (true, false, true) if left.is_declared() => Some(right),
        (true, true, false) => Some(right),
        (true, false, true) => Some(left),
        _ => None,
    }
}

fn is_open(typed: &Typed) -> bool {
    !matches!(typed.ty, Ty::Sql(_))
}

fn sqlite_union(left: &Typed, right: &Typed) -> Option<Typed> {
    let (x, y) = (left.members()?, right.members()?);
    let numeric = |members: &[Member]| members.iter().all(Member::is_number);
    if x == y || (numeric(&x) && numeric(&y)) {
        return None;
    }
    let mut union = x.to_vec();
    for member in y.iter() {
        if !union.contains(member) {
            union.push(member.clone());
        }
    }
    Some(Typed::of(Ty::Mixed(union.into())))
}

fn beside_override(union: Typed, left: Typed, right: Typed) -> Typed {
    if !left.is_declared() && !right.is_declared() {
        return union;
    }
    let own = common_type(Typed::of(left.ty), Typed::of(right.ty), SqlDialect::Sqlite);
    match (own, union.python()) {
        (Some(own), Some(python)) if own.sql().is_some() => own.shown_as(&python),
        _ => union,
    }
}

pub(super) fn is_unknown_literal(typed: &Typed) -> bool {
    typed.ty == Ty::Constant(Kind::Text)
}

pub(super) fn common_of(
    types: impl IntoIterator<Item = Typed>,
    dialect: SqlDialect,
) -> Option<Typed> {
    let mut opaque = false;
    let common = types.into_iter().try_fold(Typed::UNKNOWN, |acc, typed| {
        opaque |= !typed.is_known() && !typed.is_null();
        common_type(acc, typed, dialect)
    })?;
    Some(match (opaque, common.is_null()) {
        (true, true) => Typed::UNKNOWN,
        (true, false) => strip(common),
        (false, _) => settled(common, dialect),
    })
}

fn is_untyped(typed: &Typed) -> bool {
    typed.is_null() || is_unknown_literal(typed)
}

pub(super) fn settled(typed: Typed, dialect: SqlDialect) -> Typed {
    match dialect {
        SqlDialect::POSTGRES if is_untyped(&typed) => typed.with_sql("TEXT", dialect),
        _ if typed.is_null() => Typed::UNKNOWN,
        _ => typed,
    }
}

pub(super) fn compared(first: Typed, second: &Typed, dialect: SqlDialect) -> Typed {
    if *second == Typed::UNKNOWN {
        return if first.is_null() {
            Typed::UNKNOWN
        } else {
            first
        };
    }
    if is_untyped(&first) {
        let varying = second.name() != Some(TypeName::Char);
        return match is_untyped(second) || (is_text(second) && varying) {
            true => settled(first, dialect),
            false => compared(strip(second.clone()), second, dialect),
        };
    }
    let other = relation_operand(second).filter(|_| !is_untyped(second));
    match COMPARED_TYPE.related(dialect, relation_operand(&first), other) {
        Some(RuleType::Sql(sql)) if is_text(&first) => first.with_sql(sql, dialect),
        Some(RuleType::Sql(sql)) => Typed::of_sql(sql, dialect),
        _ => first,
    }
}

pub(super) fn unmatched(types: &[Typed]) -> Option<(&'static str, &'static str)> {
    let moment = |category| match category {
        Category::Time => Category::Date,
        other => other,
    };
    let known = |typed| {
        let name = TypeName::of(type_name(typed)?);
        Some((moment(category(name)?), name.text()?))
    };
    let mut known = types.iter().filter_map(known);
    let (first, name) = known.next()?;
    let (_, other) = known.find(|(category, _)| *category != first)?;
    Some((name, other))
}
