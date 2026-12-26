use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use crate::column::Column;
use crate::diagnostics::{Diagnostics, Rule};

use super::context::{Analyzer, Carried, JudgedView};
use super::names::{alias_name, object_name};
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
    let mut columns = match analyzer.query_columns(&view.query, None) {
        Ok(Some(columns)) => columns,
        _ => vec![Column::unknown("*")],
    };
    rename(&mut columns, view, dialect);
    for column in &mut columns {
        column.null = false;
    }
    columns
}

fn rename(columns: &mut [Column], view: &sqlparser::ast::CreateView, dialect: SqlDialect) {
    for (column, name) in columns.iter_mut().zip(&view.columns) {
        column.name = alias_name(&name.name, dialect);
    }
}

#[derive(Default)]
pub(crate) struct TenantView {
    pub(crate) carried: Option<Carried>,
    pub(crate) unpinned: Vec<String>,
}

pub(crate) fn judge_view(
    catalog: &SchemaData,
    dialect: SqlDialect,
    view: &sqlparser::ast::CreateView,
) -> TenantView {
    let mut analyzer = Analyzer::new(catalog, dialect);
    analyzer.diag = Diagnostics::collecting();
    analyzer.view = Some(Rc::new(JudgedView {
        name: object_name(&view.name),
        materialized: view.materialized,
    }));
    analyzer.tenant_sink = analyzer.tenant_sink(&view.query);
    let Ok(Some(mut columns)) = analyzer.query_columns(&view.query, None) else {
        return TenantView::default();
    };
    rename(&mut columns, view, dialect);
    let mut carried = analyzer.carried(&columns);
    if let Some(carried) = &mut carried {
        let mut met = HashSet::new();
        (carried.unpinned).retain(|found| met.insert(found.alternatives.clone()));
    }
    let found = analyzer.diag.located().into_iter();
    TenantView {
        carried,
        unpinned: found
            .filter(|(found, _)| found.rule == Rule::TenantScope)
            .map(|(found, _)| found.message)
            .collect(),
    }
}
