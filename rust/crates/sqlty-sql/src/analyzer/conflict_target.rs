use sqlparser::ast::{ConflictTarget, Ident, ObjectName, OnConflict, OnConflictAction};

use super::ast::is_do_select;
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::names::{object_name, table_key};
use crate::catalog::{fold, Arbiter};
use crate::diagnostics::Rule;

impl Analyzer<'_> {
    pub(super) fn check_conflict_target(&self, table: &ObjectName, conflict: &OnConflict) {
        match (&conflict.conflict_target, &conflict.action, self.dialect) {
            (
                Some(ConflictTarget::Columns { columns, predicate }),
                _,
                SqlDialect::Postgres(_) | SqlDialect::Sqlite,
            ) => {
                self.check_conflict_columns(table, columns, predicate.is_some());
            }
            (None, OnConflictAction::DoUpdate(update), SqlDialect::Postgres(_))
                if !is_do_select(update) =>
            {
                self.rejects(
                    "`ON CONFLICT DO UPDATE` without the columns or constraint that conflict",
                );
            }
            _ => {}
        }
    }

    fn check_conflict_columns(&self, table: &ObjectName, columns: &[Ident], filtered: bool) {
        let key = table_key(table, self.dialect);
        let names: Vec<String> = columns.iter().map(|c| fold(c, self.dialect)).collect();
        let written = |name: &String| self.schema.column(&key, name).flatten().is_some();
        if names
            .iter()
            .any(|name| !written(name) && self.system_column(name).is_some())
        {
            return;
        }
        self.check_columns_exist(table, columns.iter());
        if !names.iter().all(written) {
            return;
        }
        let list: Vec<&str> = columns.iter().map(|c| c.value.as_str()).collect();
        let (list, shown) = (list.join(", "), object_name(table));
        match self.schema.conflict_arbiter(&key, &names) {
            Some(Arbiter::Missing) => self.rejects(&format!(
                "`ON CONFLICT ({list})`: `{shown}` has no unique index on exactly these columns"
            )),
            Some(Arbiter::PartialKey) if !filtered => self.rejects(&format!(
                "`ON CONFLICT ({list})`: the unique index of `{shown}` on these columns is \
                 partial, so the target must repeat its `WHERE`"
            )),
            _ => {}
        }
    }

    fn rejects(&self, what: &str) {
        let message = format!("{} rejects {what}", self.dialect.database());
        self.diag.record(Rule::RejectedQuery, message);
    }
}
