use std::sync::{Arc, LazyLock};

use crate::column::Column;

use super::context::Analyzer;
use super::names::alias_name;
use super::{SchemaData, SqlDialect};

pub(crate) fn empty(dialect: SqlDialect) -> &'static SchemaData {
    static POSTGRES: LazyLock<SchemaData> = LazyLock::new(|| {
        crate::catalog::load_with("", "postgres", Arc::default(), false, view_columns).0
    });
    static OTHER: LazyLock<SchemaData> = LazyLock::new(SchemaData::default);
    if matches!(dialect, SqlDialect::Postgres(_)) {
        &POSTGRES
    } else {
        &OTHER
    }
}

pub(crate) fn view_columns(
    catalog: &SchemaData,
    dialect: SqlDialect,
    view: &sqlparser::ast::CreateView,
) -> Vec<Column> {
    let analyzer = Analyzer::new(catalog, dialect);
    let mut columns = match analyzer.subquery_output(&view.query, None) {
        Ok(Some(columns)) => columns,
        _ => vec![Column::unknown("*")],
    };
    for (column, name) in columns.iter_mut().zip(&view.columns) {
        column.name = alias_name(&name.name, dialect);
    }
    for column in &mut columns {
        column.null = false;
    }
    columns
}
