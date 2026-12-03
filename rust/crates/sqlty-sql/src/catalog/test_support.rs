use std::sync::Arc;

use super::{load_with, Catalog, SkippedObject};
use crate::analyzer::view_columns;

pub(crate) fn load(schema_sql: &str, dialect: &str) -> (Catalog, Vec<SkippedObject>) {
    load_with(schema_sql, dialect, Arc::default(), false, view_columns)
}
