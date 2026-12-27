use std::rc::Rc;

use sqlparser::ast::Expr;

use crate::values::{digits, Value};

use super::dialect::SqlDialect;
use super::sql_type::decimal_type;
use super::type_algebra::constant;
use super::typed::Typed;

pub(super) const DUCKDB: SqlDialect = SqlDialect::Other("duckdb");

pub(super) fn spells_literals(dialect: SqlDialect) -> bool {
    matches!(
        dialect,
        SqlDialect::Postgres(_) | SqlDialect::Sqlite | DUCKDB
    )
}

pub(super) fn number_typed(number: &str, dialect: SqlDialect) -> Typed {
    if number.contains(['.', 'e', 'E']) {
        return fraction_typed(number, dialect);
    }
    match (number.parse(), integer_type(number, dialect)) {
        (Ok(n), sql) => Typed {
            sql: sql.map(Rc::from),
            ..constant(Value::Int(n))
        },
        (Err(_), Some(sql)) => Typed::of_sql(sql, dialect),
        (Err(_), None) => Typed::python_only(match dialect {
            SqlDialect::MySql(_) if number.parse::<u64>().is_err() => decimal_type(dialect),
            _ => "int",
        }),
    }
}

fn fraction_typed(number: &str, dialect: SqlDialect) -> Typed {
    let exponent = number.contains(['e', 'E']);
    match dialect {
        SqlDialect::Postgres(_) => Typed::of_sql("DECIMAL", dialect),
        DUCKDB if !exponent => Typed::of_sql("DECIMAL", dialect),
        SqlDialect::Sqlite | DUCKDB => Typed::of_sql("DOUBLE", dialect),
        SqlDialect::ClickHouse => Typed::python_only("float"),
        _ if exponent => Typed::python_only("float"),
        _ => Typed::python_only(decimal_type(dialect)),
    }
}

pub(super) fn signed_type(inner: &Expr, dialect: SqlDialect) -> Option<&'static str> {
    let digits = digits(inner)?;
    match integer_type(&format!("-{digits}"), dialect)? {
        "INT" if dialect == DUCKDB => integer_type(digits, dialect),
        sql => Some(sql),
    }
}

fn integer_type(digits: &str, dialect: SqlDialect) -> Option<&'static str> {
    if !spells_literals(dialect) {
        return None;
    }
    if digits.parse::<i32>().is_ok() && dialect != SqlDialect::COCKROACHDB {
        return Some("INT");
    }
    if digits.parse::<i64>().is_ok() {
        return Some("BIGINT");
    }
    match dialect {
        SqlDialect::Postgres(_) => Some("DECIMAL"),
        SqlDialect::Sqlite => Some("DOUBLE"),
        _ if digits.parse::<i128>().is_ok() => Some("INT128"),
        _ => digits.parse::<u128>().ok().map(|_| "UINT128"),
    }
}
