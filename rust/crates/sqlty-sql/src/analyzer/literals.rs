use sqlparser::ast::Expr;

use crate::values::{self, Value};

use super::dialect::SqlDialect;
use super::kind::Kind;
use super::type_algebra::constant;
use super::typed::{Ty, Typed};

pub(super) const DUCKDB: SqlDialect = SqlDialect::Other("duckdb");

pub(super) fn number_typed(number: &str, dialect: SqlDialect) -> Typed {
    if number.contains(['.', 'e', 'E']) {
        return fraction_typed(number, dialect);
    }
    match (number.parse(), integer_type(number, dialect)) {
        (Ok(n), None) => constant(Value::Int(n)),
        (Ok(n), Some(sql)) => constant(Value::Int(n)).with_sql(sql, dialect),
        (Err(_), Some(sql)) => Typed::of_sql(sql, dialect),
        (Err(_), None) => Typed::constant(match dialect {
            SqlDialect::MySql(_) if number.parse::<u64>().is_err() => Kind::decimal(dialect),
            _ => Kind::Integer,
        }),
    }
}

pub(super) fn boolean_typed(dialect: SqlDialect) -> Typed {
    match dialect {
        SqlDialect::Postgres(_) | DUCKDB => Typed::of_sql("BOOLEAN", dialect),
        _ => Typed::constant(Kind::Boolean),
    }
}

fn fraction_typed(number: &str, dialect: SqlDialect) -> Typed {
    let exponent = number.contains(['e', 'E']);
    match dialect {
        SqlDialect::Postgres(_) => Typed::of_sql("DECIMAL", dialect),
        DUCKDB if !exponent => Typed::of_sql("DECIMAL", dialect),
        SqlDialect::Sqlite | DUCKDB => Typed::of_sql("DOUBLE", dialect),
        SqlDialect::ClickHouse => Typed::constant(Kind::Float),
        _ if exponent => Typed::constant(Kind::Float),
        _ => Typed::constant(Kind::decimal(dialect)),
    }
}

fn integer_type(number: &str, dialect: SqlDialect) -> Option<&'static str> {
    let (small, long) = (number.parse::<i32>(), number.parse::<i64>());
    match dialect {
        SqlDialect::COCKROACHDB if long.is_ok() => Some("BIGINT"),
        SqlDialect::Postgres(_) | SqlDialect::Sqlite if small.is_ok() => Some("INT"),
        DUCKDB if small.is_ok() => None,
        SqlDialect::Postgres(_) | SqlDialect::Sqlite | DUCKDB if long.is_ok() => Some("BIGINT"),
        SqlDialect::Postgres(_) => Some("DECIMAL"),
        SqlDialect::Sqlite => Some("DOUBLE"),
        _ => None,
    }
}

pub(super) fn column_typed(expr: &Expr, typed: Typed, dialect: SqlDialect) -> Typed {
    if dialect != DUCKDB || typed.ty != Ty::Constant(Kind::Integer) {
        return typed;
    }
    let sql = match values::number(expr) {
        Some(number) => duckdb_integer(&number),
        None => typed.values.as_ref().map(|_| "INT"),
    };
    match sql {
        Some(sql) => typed.with_sql(sql, dialect),
        None => typed,
    }
}

fn duckdb_integer(number: &str) -> Option<&'static str> {
    match number.trim_start_matches('-') {
        digits if digits.parse::<i32>().is_ok() => Some("INT"),
        _ if number.parse::<i64>().is_ok() => Some("BIGINT"),
        _ if number.parse::<i128>().is_ok() => Some("INT128"),
        _ => number.parse::<u128>().ok().map(|_| "UINT128"),
    }
}
