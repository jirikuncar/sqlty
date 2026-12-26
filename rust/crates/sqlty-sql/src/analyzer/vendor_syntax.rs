use std::ops::ControlFlow;

use sqlparser::ast::{
    BinaryOperator, CastKind, DataType, Delete, Expr, Function, FunctionArgumentClause,
    FunctionArguments, Insert, Query, SetExpr, Statement, TableFactor, Update, Visit, Visitor,
};

use super::dialect::SqlDialect;

pub(super) fn rejected(stmt: &Statement, dialect: SqlDialect) -> Option<String> {
    if !matches!(
        dialect,
        SqlDialect::MYSQL | SqlDialect::MARIADB | SqlDialect::COCKROACHDB
    ) {
        return None;
    }
    match stmt.visit(&mut Rejections { dialect }) {
        ControlFlow::Break(message) => Some(message.to_string()),
        ControlFlow::Continue(()) => None,
    }
}

struct Rejections {
    dialect: SqlDialect,
}

impl Visitor for Rejections {
    type Break = &'static str;

    fn pre_visit_statement(&mut self, stmt: &Statement) -> ControlFlow<&'static str> {
        found(statement(stmt, self.dialect))
    }

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<&'static str> {
        found(set_expr(&query.body, self.dialect))
    }

    fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> ControlFlow<&'static str> {
        found(table_factor(factor, self.dialect))
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<&'static str> {
        found(expression(expr, self.dialect))
    }
}

fn found(message: Option<&'static str>) -> ControlFlow<&'static str> {
    message.map_or(ControlFlow::Continue(()), ControlFlow::Break)
}

const MYSQL_RETURNING: &str = "MySQL has no `RETURNING`; MariaDB has it with dialect = \"mariadb\"";

fn statement(stmt: &Statement, dialect: SqlDialect) -> Option<&'static str> {
    let returns = match stmt {
        Statement::Insert(Insert { returning, .. })
        | Statement::Delete(Delete { returning, .. }) => returning.is_some(),
        Statement::Update(Update { returning, .. }) => {
            return match (dialect, returning) {
                (SqlDialect::MYSQL, Some(_)) => Some(MYSQL_RETURNING),
                (SqlDialect::MARIADB, Some(_)) => Some("MariaDB has no `UPDATE ... RETURNING`"),
                _ => None,
            };
        }
        Statement::Merge(_) if dialect == SqlDialect::COCKROACHDB => {
            return Some("CockroachDB has no `MERGE`; use UPSERT or INSERT ... ON CONFLICT");
        }
        _ => false,
    };
    (returns && dialect == SqlDialect::MYSQL).then_some(MYSQL_RETURNING)
}

fn set_expr(body: &SetExpr, dialect: SqlDialect) -> Option<&'static str> {
    match body {
        SetExpr::Values(values) if values.explicit_row && dialect == SqlDialect::MARIADB => {
            Some("MariaDB has no `VALUES ROW(...)`")
        }
        SetExpr::SetOperation { left, right, .. } => {
            set_expr(left, dialect).or_else(|| set_expr(right, dialect))
        }
        _ => None,
    }
}

fn table_factor(factor: &TableFactor, dialect: SqlDialect) -> Option<&'static str> {
    match (dialect, factor) {
        (
            SqlDialect::MARIADB,
            TableFactor::Derived { lateral: true, .. }
            | TableFactor::Function { lateral: true, .. },
        ) => Some("MariaDB has no `LATERAL`"),
        (SqlDialect::COCKROACHDB, TableFactor::JsonTable { .. }) => {
            Some("CockroachDB has no `JSON_TABLE`")
        }
        (
            SqlDialect::COCKROACHDB,
            TableFactor::Table {
                sample: Some(_), ..
            },
        ) => Some("CockroachDB has no `TABLESAMPLE`"),
        _ => None,
    }
}

fn expression(expr: &Expr, dialect: SqlDialect) -> Option<&'static str> {
    if dialect != SqlDialect::MARIADB {
        return None;
    }
    match expr {
        Expr::BinaryOp {
            op: BinaryOperator::LongArrow,
            ..
        } => Some("MariaDB has no `->>` operator; use JSON_UNQUOTE(JSON_EXTRACT(...))"),
        Expr::BinaryOp {
            op: BinaryOperator::Arrow,
            ..
        } => Some("MariaDB has no `->` operator; use JSON_EXTRACT(...)"),
        Expr::Cast {
            kind: CastKind::Cast,
            data_type: DataType::JSON,
            ..
        } => Some("MariaDB has no `CAST(... AS JSON)`"),
        Expr::Function(function) if json_returning(function) => {
            Some("MariaDB has no `JSON_VALUE(... RETURNING type)`")
        }
        _ => None,
    }
}

fn json_returning(function: &Function) -> bool {
    let FunctionArguments::List(list) = &function.args else {
        return false;
    };
    list.clauses
        .iter()
        .any(|clause| matches!(clause, FunctionArgumentClause::JsonReturningClause(_)))
}
