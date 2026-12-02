use sqlparser::ast::{Expr, Statement};
use sqlparser::parser::Parser;

use super::preprocess::parse_first;
use super::SqlDialect;

pub(super) fn statement(sql: &str, dialect: SqlDialect) -> Statement {
    parse_first(sql, dialect).expect("test SQL parses")
}

pub(super) fn expr(sql: &str) -> Expr {
    let dialect = SqlDialect::Postgres.parser_dialect();
    Parser::new(dialect.as_ref())
        .try_with_sql(sql)
        .and_then(|mut parser| parser.parse_expr())
        .expect("test expression parses")
}
