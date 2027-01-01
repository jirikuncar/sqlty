use std::rc::Rc;
use std::sync::Arc;

use sqlparser::ast::{BinaryOperator, Expr};

use crate::values::{self, Reliance, Value as Lit, ValueSet};

use super::dialect::SqlDialect;
use super::literals::DUCKDB;
use super::python_type;
use super::sql_type::{array_element, type_base};
use super::typed::Typed;
use super::DECIMAL;

pub(super) fn constant(value: Lit) -> Typed {
    Typed::of_values(ValueSet::new([value], Reliance::Nothing), None).unwrap_or(Typed::UNKNOWN)
}

pub(super) fn value_set(typed: &Typed) -> Option<Vec<Lit>> {
    typed.values.as_deref().map(<[Lit]>::to_vec)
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

pub(super) const NUMERIC_RANKS: [&[&str]; 6] = [
    &["SMALLINT", "TINYINT"],
    &["INT", "MEDIUMINT"],
    &["BIGINT"],
    &["DECIMAL", "NUMERIC"],
    &["FLOAT", "REAL"],
    &["DOUBLE"],
];

pub(super) fn numeric_rank(sql_type: &str) -> Option<usize> {
    NUMERIC_RANKS
        .iter()
        .position(|names| names.contains(&sql_type))
}

pub(super) fn mysql_numeric_rank(typed: &Typed) -> Option<usize> {
    const CONVERTED: [(&[&str], usize); 3] = [
        (
            &[
                "UTINYINT",
                "USMALLINT",
                "UMEDIUMINT",
                "UINT",
                "UBIGINT",
                "YEAR",
                "BIT",
                "BOOLEAN",
            ],
            2,
        ),
        (&["UDECIMAL"], 3),
        (&["UDOUBLE", "TEXT", "VARCHAR", "CHAR", "ENUM", "SET"], 5),
    ];
    let ty = rule_type(typed)?;
    numeric_rank(ty).or_else(|| {
        CONVERTED
            .iter()
            .find_map(|(names, rank)| names.contains(&ty).then_some(*rank))
    })
}

pub(super) fn sqlite_numeric_rank(typed: &Typed) -> Option<usize> {
    let ty = rule_type(typed)?;
    numeric_rank(ty).or(match ty {
        "BOOLEAN" => Some(2),
        "TEXT" | "VARCHAR" | "CHAR" | "BLOB" | "VARBINARY" | "BINARY" => Some(5),
        _ => None,
    })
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
    let postgres = matches!(dialect, SqlDialect::Postgres(_));
    if postgres {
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
    if matches!(dialect, SqlDialect::MySql(_)) {
        fn mysql_category(typed: &Typed) -> Option<&str> {
            match python_kind(typed) {
                Some("bool") if typed.sql.is_none() => Some("BOOLEAN"),
                _ => category(typed),
            }
        }
        let (a, b) = (mysql_category(&left)?, mysql_category(&right)?);
        return mysql_common_type(a, b).map(|common| Typed::of_sql(common, dialect));
    }
    let named = match dialect {
        SqlDialect::Postgres(_) | SqlDialect::Sqlite => named_integer(&left, &right).cloned(),
        DUCKDB => duckdb_common(&left, &right).map(|sql| Typed::of_sql(sql, dialect)),
        _ => None,
    };
    if named.is_some() {
        return named;
    }
    if let (true, Some(name)) = (postgres, pg_name(&left, &right)) {
        return Some(name.clone());
    }
    let (a, b) = (category(&left)?, category(&right)?);
    const TEMPORAL: [&str; 3] = ["DATE", "TIMESTAMP", "TIMESTAMPTZ"];
    let temporal = |ty: &str| TEMPORAL.iter().position(|known| *known == ty);
    let common = (numeric_rank(a).zip(numeric_rank(b)))
        .map(|(x, y)| NUMERIC_RANKS[x.max(y)][0])
        .or_else(|| (is_text(&left) && is_text(&right)).then_some(a))
        .or_else(|| {
            temporal(a)
                .zip(temporal(b))
                .map(|(x, y)| TEMPORAL[x.max(y)])
        })?;
    Some(Typed::of_sql(common, dialect))
}

fn pg_name<'a>(left: &'a Typed, right: &'a Typed) -> Option<&'a Typed> {
    let base = |typed: &'a Typed| typed.sql().map(type_base);
    match (base(left)?, base(right)?) {
        ("NAME", "NAME" | "TEXT" | "VARCHAR" | "CHAR") | ("TEXT", "NAME") => Some(left),
        ("VARCHAR" | "CHAR", "NAME") => Some(right),
        _ => None,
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

#[rustfmt::skip]
const DUCKDB_INTEGERS: [(&str, bool, u32); 10] = [
    ("TINYINT", true, 7), ("SMALLINT", true, 15), ("INT", true, 31), ("BIGINT", true, 63),
    ("INT128", true, 127), ("UTINYINT", false, 8), ("USMALLINT", false, 16), ("UINT", false, 32),
    ("UBIGINT", false, 64), ("UINT128", false, 128),
];

fn duckdb_common(left: &Typed, right: &Typed) -> Option<&'static str> {
    let integer = |typed: &Typed| {
        let mut types = DUCKDB_INTEGERS.iter();
        types.find(|(name, _, _)| typed.sql() == Some(name))
    };
    let fraction = |typed: &Typed| {
        let rank = numeric_rank(operand_type(typed)?)?;
        NUMERIC_RANKS
            .get(3..)?
            .get(rank.checked_sub(3)?)?
            .first()
            .copied()
    };
    let (left, right) = match (integer(left), integer(right)) {
        (Some(left), Some(right)) => (left, right),
        (Some(_), None) => return fraction(right),
        (None, Some(_)) => return fraction(left),
        (None, None) => return None,
    };
    let (signed, bits) = (left.1 || right.1, left.2.max(right.2));
    let mut types = DUCKDB_INTEGERS.iter();
    types
        .find(|(_, sign, width)| *sign == signed && *width >= bits)
        .map(|(name, _, _)| *name)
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

fn mysql_common_type<'a>(a: &'a str, b: &'a str) -> Option<&'a str> {
    const TEMPORAL: [&str; 5] = ["DATE", "TIME", "DATETIME", "TIMESTAMP", "TIMESTAMPTZ"];
    const BINARY: [&str; 6] = [
        "VARBINARY",
        "BINARY",
        "BLOB",
        "TINYBLOB",
        "MEDIUMBLOB",
        "LONGBLOB",
    ];
    let rank = |ty: &str| match ty {
        "BOOLEAN" | "YEAR" => Some(0),
        _ => numeric_rank(
            ty.strip_prefix('U')
                .filter(|signed| numeric_rank(signed).is_some())
                .unwrap_or(ty),
        ),
    };
    let known = |ty: &str| {
        rank(ty).is_some()
            || TEMPORAL.contains(&ty)
            || BINARY.contains(&ty)
            || matches!(ty, "TEXT" | "VARCHAR" | "CHAR" | "JSON")
    };
    if a != b && (a == "BIT" || b == "BIT") {
        let other = if a == "BIT" { b } else { a };
        return Some(match (other, mysql_integer(other)) {
            ("FLOAT" | "REAL" | "DOUBLE", _) => "DOUBLE",
            (_, Some((4, true))) => "UBIGINT",
            ("YEAR", _) | (_, Some((_, true))) => "UINT",
            _ if rank(other).is_some() => "DECIMAL",
            _ => "VARBINARY",
        });
    }
    if !known(a) || !known(b) {
        return None;
    }
    if let (Some((x, x_unsigned)), Some((y, y_unsigned))) = (mysql_integer(a), mysql_integer(b)) {
        let (unsigned, signed) = match (x_unsigned, y_unsigned) {
            (true, true) => return Some(MYSQL_UNSIGNED[x.max(y)]),
            (false, false) => return Some(MYSQL_SIGNED[x.max(y)]),
            (true, false) => (x, y),
            (false, true) => (y, x),
        };
        return Some(match MYSQL_SIGNED.get(signed.max(unsigned + 1)) {
            Some(wider) => wider,
            None => "DECIMAL",
        });
    }
    Some(match (rank(a), rank(b)) {
        (Some(x), Some(y)) => NUMERIC_RANKS[x.max(y)][0],
        _ if a == b => a,
        _ if TEMPORAL.contains(&a) && TEMPORAL.contains(&b) => "DATETIME",
        _ if BINARY.contains(&a) || BINARY.contains(&b) => "VARBINARY",
        _ => "TEXT",
    })
}

const MYSQL_SIGNED: [&str; 5] = ["TINYINT", "SMALLINT", "MEDIUMINT", "INT", "BIGINT"];
const MYSQL_UNSIGNED: [&str; 5] = ["UTINYINT", "USMALLINT", "UMEDIUMINT", "UINT", "UBIGINT"];

fn mysql_integer(ty: &str) -> Option<(usize, bool)> {
    let ty = if ty == "BOOLEAN" { "TINYINT" } else { ty };
    MYSQL_SIGNED
        .iter()
        .position(|name| *name == ty)
        .map(|width| (width, false))
        .or_else(|| {
            MYSQL_UNSIGNED
                .iter()
                .position(|name| *name == ty)
                .map(|width| (width, true))
        })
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
    let rank = |typed: &Typed| operand_type(typed).and_then(numeric_rank);
    let base = |typed: &Typed| typed.sql().map(type_base).unwrap_or_default().to_string();
    let string = |sql: &str| Typed {
        sql: Some(Rc::from(sql)),
        ..first.clone()
    };
    let promoted = match (rank(&first), rank(second)) {
        (Some(0..=2), Some(3)) => "DECIMAL",
        (Some(0..=3), Some(4..)) => "DOUBLE",
        _ => match (base(&first).as_str(), base(second).as_str()) {
            ("VARCHAR", "CHAR") => return string("CHAR"),
            ("VARCHAR", _) | ("CHAR", "TEXT" | "NAME") => return string("TEXT"),
            ("SMALLINT" | "INT" | "BIGINT", "OID") => "OID",
            ("TIME", "TIMETZ") => "TIMETZ",
            ("TIME", "INTERVAL") => "INTERVAL",
            ("BIT", "VARBIT") => "VARBIT",
            ("CIDR", _) => "INET",
            _ => return first,
        },
    };
    Typed::of_sql(promoted, dialect)
}

pub(super) fn unmatched(types: &[Typed]) -> Option<(&str, &str)> {
    let known: Vec<(char, &str)> = types.iter().filter_map(pg_category).collect();
    let &(first, name) = known.first()?;
    let &(_, other) = known.iter().find(|(category, _)| *category != first)?;
    Some((name, other))
}

fn pg_category(typed: &Typed) -> Option<(char, &str)> {
    let name = match typed.sql() {
        Some(sql) => type_base(sql),
        None if python_kind(typed) == Some("bool") => "BOOLEAN",
        None => operand_type(typed)?,
    };
    let category = match name {
        _ if numeric_rank(name).is_some() => 'N',
        "TEXT" | "VARCHAR" | "CHAR" | "NAME" => 'S',
        "BOOLEAN" => 'B',
        "DATE" | "TIMESTAMP" | "TIMESTAMPTZ" | "TIME" | "TIMETZ" => 'D',
        "INTERVAL" => 'T',
        "JSON" | "JSONB" => 'J',
        "UUID" => 'U',
        _ => return None,
    };
    Some((category, name))
}

pub(super) fn category(typed: &Typed) -> Option<&str> {
    match (typed.sql(), python_kind(typed)) {
        (None, Some("str")) => Some("TEXT"),
        _ => operand_type(typed),
    }
}
