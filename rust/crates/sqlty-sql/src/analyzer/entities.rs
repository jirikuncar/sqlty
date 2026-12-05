use super::context::Analyzer;
use crate::diagnostics::Rule;

impl<'s> Analyzer<'s> {
    pub(super) fn entity_side(&self, table: &'s str, column: &'s str) -> Option<Side<'s>> {
        let entity = self.schema.catalog().entity(table, column)?;
        Some(Side {
            table: table.rsplit('.').next().unwrap_or(table),
            column,
            entity,
        })
    }

    pub(super) fn report_entities(&self, a: &Side, b: &Side, keys: bool) {
        if a.entity == b.entity {
            return;
        }
        let named = |side: &Side| {
            let table = side.entity.0.rsplit('.').next().unwrap_or(side.entity.0);
            if a.entity.0 == b.entity.0 {
                format!("{table}.{}", side.entity.1)
            } else {
                table.to_string()
            }
        };
        let message = format!(
            "{}.{} holds {} keys, {}.{} holds {} keys",
            a.table,
            a.column,
            named(a),
            b.table,
            b.column,
            named(b)
        );
        if keys {
            self.diag
                .record_shadowed(Rule::EntityMismatch, message, Rule::ForeignKeyMismatch);
        } else {
            self.diag.record(Rule::EntityMismatch, message);
        }
    }
}

#[derive(Clone)]
pub(super) struct Side<'r> {
    table: &'r str,
    column: &'r str,
    entity: (&'r str, &'r str),
}
