use sqlparser::ast::Statement;

use super::preprocess::parse_first;
use super::SqlDialect;

pub(super) fn statement(sql: &str, dialect: SqlDialect) -> Statement {
    parse_first(sql, dialect).expect("test SQL parses")
}
