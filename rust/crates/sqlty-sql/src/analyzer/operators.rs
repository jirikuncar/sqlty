use sqlparser::ast::{BinaryOperator, Expr, UnaryOperator, Value};

use super::dialect::SqlDialect;
use super::expr::{array_element, from_sql_type};
use super::inference::{binary_rules, operand, prefix_rules, BinaryRule, Operand, RuleType};
use super::literals::{merge, python_kind, strip};
use super::query::Analyzer;
use super::scope::Scope;
use super::typed::Typed;
use super::{Inferred, DECIMAL};

impl Analyzer<'_> {
    pub(super) fn binary_op(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        scope: &Scope,
    ) -> Inferred<Typed> {
        use BinaryOperator::*;
        let interval = matches!(left, Expr::Interval(_)) || matches!(right, Expr::Interval(_));
        if self.dialect == SqlDialect::MySql && matches!(op, Plus | Minus) && interval {
            let (l, r) = (self.expr(left, scope)?, self.expr(right, scope)?);
            if let Some(typed) = mysql_date_add(op, (left, &l), (right, &r)) {
                return Ok(from_sql_type(typed, self.dialect));
            }
        }
        let Some((rule, operands)) = self.binary_rule(left, op, right, scope)? else {
            return Ok(Typed::UNKNOWN);
        };
        let reads = !matches!(
            rule.result,
            RuleType::Sql(_) | RuleType::Any | RuleType::Unknown
        );
        let (l, r) = match operands {
            Some(operands) => operands,
            None if reads => self.rule_operands(left, op, right, scope)?,
            None => (Typed::UNKNOWN, Typed::UNKNOWN),
        };
        let rank = |t: &Typed| match self.dialect {
            SqlDialect::MySql => mysql_numeric_rank(t),
            SqlDialect::Sqlite => sqlite_numeric_rank(t),
            _ => operand_type(t).and_then(numeric_rank),
        };
        let promoted = |least: usize| {
            rank(&l).zip(rank(&r)).map_or(Typed::UNKNOWN, |(a, b)| {
                from_sql_type(NUMERIC_RANKS[a.max(b).max(least)][0], self.dialect)
            })
        };
        Ok(match rule.result {
            RuleType::Sql(name) => from_sql_type(name, self.dialect),
            RuleType::Any => Typed::python_only("typing.Any"),
            RuleType::Unknown => Typed::UNKNOWN,
            RuleType::Promote => promoted(0),
            RuleType::PromoteToDecimal => promoted(3),
            RuleType::PromoteLeft => rank(&l).map_or(Typed::UNKNOWN, |a| {
                from_sql_type(NUMERIC_RANKS[a][0], self.dialect)
            }),
            RuleType::Left => l,
            RuleType::Right => r,
            RuleType::Common => common_type(l, r, self.dialect).unwrap_or(Typed::UNKNOWN),
        })
    }

    pub(super) fn prefix_op(
        &self,
        op: &UnaryOperator,
        operand: &Expr,
        scope: &Scope,
    ) -> Inferred<Typed> {
        Ok(match self.prefix_rule(op, operand, scope)? {
            Some((rule, typed)) => self.prefixed(rule, typed),
            None => Typed::UNKNOWN,
        })
    }

    pub(super) fn prefixed(&self, rule: &BinaryRule, typed: Typed) -> Typed {
        let RuleType::Sql(name) = rule.result else {
            return strip(typed, self.dialect);
        };
        from_sql_type(name, self.dialect)
    }

    pub(super) fn prefix_rule(
        &self,
        op: &UnaryOperator,
        operand: &Expr,
        scope: &Scope,
    ) -> Inferred<Option<(&'static BinaryRule, Typed)>> {
        let rules = prefix_rules(op);
        if rules.is_empty() {
            return Ok(None);
        }
        let typed = self.expr(operand, scope)?;
        Ok(self.prefix_rule_of(op, &typed).map(|rule| (rule, typed)))
    }

    pub(super) fn prefix_rule_of(
        &self,
        op: &UnaryOperator,
        typed: &Typed,
    ) -> Option<&'static BinaryRule> {
        prefix_rules(op).iter().find(|rule| {
            rule.applies(
                self.dialect,
                self.schema.extensions(),
                None,
                rule_operand(typed),
            )
        })
    }

    fn rule_operands(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        scope: &Scope,
    ) -> Inferred<(Typed, Typed)> {
        let (l, r) = (self.expr(left, scope)?, self.expr(right, scope)?);
        if !is_arithmetic(op) {
            return Ok((l, r));
        }
        let wild = |expr: &Expr| matches!(expr, Expr::Value(v) if matches!(v.value, Value::Null | Value::Placeholder(_)));
        Ok(match (wild(left), wild(right)) {
            (true, false) => (r.clone(), r),
            (false, true) => (l.clone(), l),
            _ => (l, r),
        })
    }

    pub(super) fn binary_rule(
        &self,
        left: &Expr,
        op: &BinaryOperator,
        right: &Expr,
        scope: &Scope,
    ) -> Inferred<Option<RuleMatch>> {
        let rules = binary_rules(op);
        if rules.is_empty() {
            return Ok(None);
        }
        let reads_left = rules.iter().any(BinaryRule::reads_left);
        let reads_right = rules.iter().any(BinaryRule::reads_right);
        if reads_left && reads_right || (reads_left || reads_right) && is_arithmetic(op) {
            let typed = self.rule_operands(left, op, right, scope)?;
            let (l, r) = (rule_operand(&typed.0), rule_operand(&typed.1));
            let found = rules
                .iter()
                .find(|rule| rule.applies(self.dialect, self.schema.extensions(), l, r));
            return Ok(found.map(|rule| (rule, Some(typed.clone()))));
        }
        let side = |read: bool, expr: &Expr| -> Inferred<Option<Typed>> {
            read.then(|| self.expr(expr, scope)).transpose()
        };
        let (l, r) = (side(reads_left, left)?, side(reads_right, right)?);
        let (l, r) = (
            l.as_ref().and_then(rule_operand),
            r.as_ref().and_then(rule_operand),
        );
        let found = rules
            .iter()
            .find(|rule| rule.applies(self.dialect, self.schema.extensions(), l, r));
        Ok(found.map(|rule| (rule, None)))
    }
}

type RuleMatch = (&'static BinaryRule, Option<(Typed, Typed)>);

fn rule_type(typed: &Typed) -> Option<&str> {
    operand_type(typed).or_else(|| (python_kind(typed) == Some("str")).then_some("TEXT"))
}

fn rule_operand(typed: &Typed) -> Option<Operand> {
    operand(typed.sql().or_else(|| rule_type(typed)))
}

pub(super) fn type_base(sql_type: &str) -> &str {
    sql_type.split(['(', '<']).next().unwrap_or_default().trim()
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

fn mysql_numeric_rank(typed: &Typed) -> Option<usize> {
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

fn sqlite_numeric_rank(typed: &Typed) -> Option<usize> {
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

fn is_arithmetic(op: &BinaryOperator) -> bool {
    use BinaryOperator::*;
    matches!(op, Plus | Minus | Multiply | Divide | Modulo)
}

pub(super) fn common_type(left: Typed, right: Typed, dialect: SqlDialect) -> Option<Typed> {
    if right == Typed::UNKNOWN || left == right {
        return Some(left);
    }
    if left == Typed::UNKNOWN {
        return Some(right);
    }
    if let Some(merged) = merge(&left, &right, dialect) {
        return merged;
    }
    let postgres = dialect == SqlDialect::Postgres;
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
                SqlDialect::Postgres => operand_type(other) == Some("SMALLINT"),
                SqlDialect::MySql => operand_type(other) == Some("UBIGINT"),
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
        let elem = |ty: &str| from_sql_type(ty, dialect);
        let elem = common_type(elem(x), elem(y), dialect)?.sql?;
        return Some(from_sql_type(&format!("ARRAY<{elem}>"), dialect));
    }
    if dialect == SqlDialect::MySql {
        fn mysql_category(typed: &Typed) -> Option<&str> {
            match python_kind(typed) {
                Some("bool") if typed.sql.is_none() => Some("BOOLEAN"),
                _ => category(typed),
            }
        }
        let (a, b) = (mysql_category(&left)?, mysql_category(&right)?);
        return mysql_common_type(a, b).map(|common| from_sql_type(common, dialect));
    }
    let (a, b) = (category(&left)?, category(&right)?);
    const TEMPORAL: [&str; 3] = ["DATE", "TIMESTAMP", "TIMESTAMPTZ"];
    let common = if let (Some(x), Some(y)) = (numeric_rank(a), numeric_rank(b)) {
        NUMERIC_RANKS[x.max(y)][0]
    } else if is_text(&left) && is_text(&right) {
        a
    } else if let (Some(x), Some(y)) = (
        TEMPORAL.iter().position(|ty| *ty == a),
        TEMPORAL.iter().position(|ty| *ty == b),
    ) {
        TEMPORAL[x.max(y)]
    } else {
        return None;
    };
    Some(from_sql_type(common, dialect))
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
    types.into_iter().try_fold(Typed::UNKNOWN, |acc, typed| {
        common_type(acc, typed, dialect)
    })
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
        "TEXT" | "VARCHAR" | "CHAR" => 'S',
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
