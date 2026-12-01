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

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::super::test_support::reports;
    use super::*;

    fn sql(ty: &str) -> Typed {
        Typed::of_sql(ty, SqlDialect::Postgres)
    }

    fn literal(python: &str) -> Typed {
        Typed::python_only(python)
    }

    fn common(left: Typed, right: Typed) -> String {
        match common_type(left, right, SqlDialect::Postgres) {
            Some(typed) => format!(
                "{} | {}",
                typed.python().unwrap_or("?"),
                typed.sql().unwrap_or("?")
            ),
            None => "conflict".to_string(),
        }
    }

    #[test]
    fn type_base_drops_parameters() {
        assert_eq!(type_base("DECIMAL(10, 2)"), "DECIMAL");
        assert_eq!(type_base("ARRAY<INT>"), "ARRAY");
        assert_eq!(type_base("TEXT"), "TEXT");
        assert_eq!(type_base(""), "");
    }

    #[test]
    fn operand_type_reads_the_sql_type_then_the_literal() {
        assert_eq!(operand_type(&sql("DECIMAL(10, 2)")), Some("DECIMAL"));
        assert_eq!(operand_type(&literal("int")), Some("INT"));
        assert_eq!(operand_type(&literal("float")), Some("DOUBLE"));
        assert_eq!(operand_type(&literal(DECIMAL)), Some("DECIMAL"));
        assert_eq!(operand_type(&literal("str")), None);
        assert_eq!(operand_type(&Typed::UNKNOWN), None);
    }

    #[test]
    fn text_is_text_varchar_char_or_a_string_literal() {
        assert!(is_text(&sql("TEXT")));
        assert!(is_text(&sql("VARCHAR(20)")));
        assert!(is_text(&sql("CHAR(2)")));
        assert!(is_text(&literal("str")));
        assert!(!is_text(&sql("INT")));
        assert!(!is_text(&Typed::UNKNOWN));
    }

    #[test]
    fn numeric_rank_orders_the_promotion_chain() {
        let ranks: Vec<_> = ["SMALLINT", "INT", "BIGINT", "DECIMAL", "REAL", "DOUBLE"]
            .into_iter()
            .map(|ty| numeric_rank(ty).unwrap())
            .collect();
        assert_eq!(ranks, [0, 1, 2, 3, 4, 5]);
        assert_eq!(numeric_rank("TEXT"), None);
        assert_eq!(numeric_rank("TINYINT"), numeric_rank("SMALLINT"));
    }

    fn arithmetic_type(left: &str, symbol: &str, right: &str, dialect: &str) -> Option<String> {
        thread_local! {
            static SCHEMAS: std::cell::RefCell<std::collections::HashMap<String, crate::analyzer::Schema>> =
                std::cell::RefCell::default();
        }
        const TYPES: [&str; 11] = [
            "SMALLINT",
            "INT",
            "BIGINT",
            "DECIMAL",
            "DOUBLE",
            "DATE",
            "TIME",
            "TIMESTAMP",
            "TIMESTAMPTZ",
            "INTERVAL",
            "TEXT",
        ];
        let column = |ty: &str| format!("c_{}", ty.to_lowercase());
        let ddl = TYPES
            .iter()
            .map(|ty| {
                let declared = if *ty == "DOUBLE" {
                    "DOUBLE PRECISION"
                } else {
                    ty
                };
                format!("{} {declared}", column(ty))
            })
            .collect::<Vec<_>>()
            .join(", ");
        let schema = SCHEMAS.with_borrow_mut(|schemas| {
            schemas
                .entry(dialect.to_string())
                .or_insert_with(|| {
                    crate::analyzer::load_schema(&format!("CREATE TABLE t ({ddl})"), dialect)
                })
                .clone()
        });
        crate::analyzer::analyze_select(
            &format!(
                "SELECT {} {symbol} {} AS x FROM t",
                column(left),
                column(right)
            ),
            dialect,
            Some(&schema),
        )
        .and_then(|columns| columns[0].sql_type.clone())
    }

    #[test]
    fn arithmetic_promotes_numbers_and_types_date_math() {
        let operators = ["+", "-", "*", "/"];
        let types = [
            "SMALLINT",
            "INT",
            "BIGINT",
            "DECIMAL",
            "DOUBLE",
            "DATE",
            "TIME",
            "TIMESTAMP",
            "TIMESTAMPTZ",
            "INTERVAL",
            "TEXT",
        ];
        let mut lines = Vec::new();
        for symbol in operators {
            for left in types {
                for right in types {
                    if let Some(result) = arithmetic_type(left, symbol, right, "postgres") {
                        lines.push(format!("{left} {symbol} {right} = {result}"));
                    }
                }
            }
        }
        insta::assert_snapshot!(lines.join("\n"));
    }

    #[test]
    fn mysql_division_is_at_least_decimal() {
        assert_eq!(
            arithmetic_type("INT", "/", "INT", "mysql").as_deref(),
            Some("DECIMAL")
        );
        assert_eq!(
            arithmetic_type("INT", "/", "INT", "postgres").as_deref(),
            Some("INT")
        );
        assert_eq!(
            arithmetic_type("INT", "/", "DOUBLE", "mysql").as_deref(),
            Some("DOUBLE")
        );
    }

    #[test]
    fn arithmetic_with_an_unknown_operand_has_no_type() {
        assert_eq!(arithmetic_type("INT", "+", "TEXT", "postgres"), None);
        assert_eq!(arithmetic_type("DATE", "*", "INT", "postgres"), None);
    }

    #[test]
    fn common_type_follows_postgres_union_rules() {
        let cases = [
            ("INT", "INT"),
            ("INT", "BIGINT"),
            ("SMALLINT", "DECIMAL"),
            ("BIGINT", "DOUBLE"),
            ("TEXT", "VARCHAR"),
            ("VARCHAR", "TEXT"),
            ("DATE", "TIMESTAMP"),
            ("TIMESTAMP", "TIMESTAMPTZ"),
            ("INT", "TEXT"),
            ("BOOLEAN", "INT"),
            ("DATE", "TIME"),
            ("ARRAY<INT>", "ARRAY<BIGINT>"),
            ("ARRAY<INT>", "ARRAY<TEXT>"),
            ("ARRAY<INT>", "INT"),
        ];
        let mut lines: Vec<String> = cases
            .iter()
            .map(|(left, right)| format!("{left} + {right} -> {}", common(sql(left), sql(right))))
            .collect();
        lines.push(format!(
            "unknown + INT -> {}",
            common(Typed::UNKNOWN, sql("INT"))
        ));
        lines.push(format!(
            "INT + unknown -> {}",
            common(sql("INT"), Typed::UNKNOWN)
        ));
        lines.push(format!(
            "'str' + TEXT -> {}",
            common(literal("str"), sql("TEXT"))
        ));
        lines.push(format!(
            "'str' + INT -> {}",
            common(literal("str"), sql("INT"))
        ));
        lines.push(format!(
            "1 + SMALLINT -> {}",
            common(literal("int"), sql("SMALLINT"))
        ));
        lines.push(format!(
            "1 + BIGINT -> {}",
            common(literal("int"), sql("BIGINT"))
        ));
        insta::assert_snapshot!(lines.join("\n"));
    }

    #[test]
    fn common_of_folds_every_input_and_fails_on_a_conflict() {
        let ints = [sql("INT"), literal("int"), Typed::UNKNOWN];
        assert_eq!(
            common_of(ints, SqlDialect::Postgres).and_then(|typed| typed.sql),
            Some("INT".into())
        );
        let mixed = [sql("INT"), sql("TEXT")];
        assert_eq!(common_of(mixed, SqlDialect::Postgres), None);
        assert_eq!(
            common_of([], SqlDialect::Postgres),
            Some(Typed::UNKNOWN),
            "no inputs give an unknown type"
        );
    }

    #[test]
    fn category_treats_string_literals_as_text() {
        assert_eq!(category(&literal("str")), Some("TEXT"));
        assert_eq!(category(&sql("BIGINT")), Some("BIGINT"));
        assert_eq!(category(&Typed::UNKNOWN), None);
    }

    #[test]
    fn unknown_literals_are_untyped_strings() {
        assert!(is_unknown_literal(&literal("str")));
        assert!(!is_unknown_literal(&sql("TEXT")));
        assert!(!is_unknown_literal(&literal("int")));
    }

    #[test]
    fn binary_operators_in_queries() {
        let ddl = "CREATE TABLE t (i INT NOT NULL, s SMALLINT, b BIGINT, n NUMERIC(8, 2), \
                   d DATE, ts TIMESTAMP, tz TIMESTAMPTZ, iv INTERVAL, txt TEXT, flag BOOLEAN)";
        let queries = [
            "SELECT i + s AS a, i * b AS b, s - n AS c, i / i AS d, i % s AS e FROM t",
            "SELECT i + 1.5 AS a, i + 1 AS b, n * 2 AS c FROM t",
            "SELECT d + 1 AS a, d - d AS b, d + iv AS c, ts - ts AS d, tz - iv AS e, iv * 2 AS f FROM t",
            "SELECT txt || 'x' AS a, txt || i AS b, 'a' || 'b' AS c FROM t",
            "SELECT i = 1 AS a, txt LIKE 'a%' AS b, i IS NULL AS c, NOT flag AS d, i BETWEEN 1 AND 2 AS e FROM t",
            "SELECT i IN (1, 2) AS a, i = ANY(ARRAY[1, 2]) AS b, flag AND true AS c, flag OR NULL AS d FROM t",
            "SELECT NULL + 1 AS a, 1 + NULL AS b, NULL AS c FROM t",
            "SELECT i + txt AS a FROM t",
            "SELECT 2 ^ 3 AS a, 7 & 3 AS b, 1 << 2 AS c, -i AS d, +n AS e, ~i AS f FROM t",
        ];
        insta::assert_snapshot!(reports(&queries, "postgres", Some(ddl)));
    }

    #[test]
    fn division_differs_between_postgres_and_mysql() {
        let ddl = "CREATE TABLE t (a INT NOT NULL, b INT NOT NULL)";
        let query = ["SELECT a / b AS q, a DIV b AS d, a % b AS m FROM t"];
        let postgres = reports(&query, "postgres", Some(ddl));
        let mysql = reports(&query, "mysql", Some(ddl));
        insta::assert_snapshot!(format!("postgres:\n{postgres}\nmysql:\n{mysql}"));
    }
}
