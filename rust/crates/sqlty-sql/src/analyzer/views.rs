use std::cell::RefCell;
use std::collections::HashSet;
use std::rc::Rc;
use std::sync::{Arc, LazyLock};

use crate::column::Column;
use crate::diagnostics::Diagnostics;

use super::context::{Analyzer, Carried, Hidden, JudgedView};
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
    pub(crate) carried: Carried,
    pub(crate) hidden: Hidden,
}

pub(crate) fn judge_view(
    catalog: &SchemaData,
    dialect: SqlDialect,
    view: &sqlparser::ast::CreateView,
    returned: &[String],
    stored: bool,
) -> TenantView {
    let judged = Rc::new(JudgedView {
        stored,
        hidden: RefCell::default(),
    });
    let mut analyzer = Analyzer::new(catalog, dialect);
    analyzer.diag = Diagnostics::collecting();
    analyzer.view = Some(Rc::clone(&judged));
    analyzer.tenant_sink = analyzer.tenant_sink(&view.query);
    let Ok(Some(mut columns)) = analyzer.query_columns(&view.query, None) else {
        return TenantView::default();
    };
    rename(&mut columns, view, dialect);
    let mut carried = analyzer.carried(&columns).unwrap_or_default();
    let mut met = HashSet::new();
    (carried.unpinned).retain(|found| met.insert(found.alternatives.clone()));
    let names: HashSet<String> = (returned.iter())
        .map(|name| analyzer.column_key(name))
        .collect();
    let mut hidden = carried.returned_by(|column| names.contains("*") || names.contains(column));
    hidden.append(&mut judged.hidden.borrow_mut());
    TenantView { carried, hidden }
}
