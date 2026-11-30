//! `missing-where`: an `UPDATE` or `DELETE` that touches every row.

use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_statements, FromTable, ObjectName, Statement, TableFactor, TableWithJoins,
};
use sqlparser::tokenizer::Span;

/// The message and keyword span of each `UPDATE` or `DELETE` of `stmt`, CTEs included,
/// with neither `WHERE` nor `LIMIT`. An `EXPLAIN` without `ANALYZE` runs none.
pub(super) fn missing_where(stmt: &Statement) -> Vec<(String, Span)> {
    let mut found = Vec::new();
    if matches!(stmt, Statement::Explain { analyze: false, .. }) {
        return found;
    }
    let _ = visit_statements(stmt, |stmt| {
        let (keyword, verb, target, token) = match stmt {
            Statement::Update(update) if update.selection.is_none() && update.limit.is_none() => {
                let target = name(&update.table.relation);
                ("UPDATE", "changes", target, &update.update_token)
            }
            Statement::Delete(delete) if delete.selection.is_none() && delete.limit.is_none() => {
                let (FromTable::WithFromKeyword(from) | FromTable::WithoutKeyword(from)) =
                    &delete.from;
                let target = match &delete.tables[..] {
                    [table, ..] => Some(aliased(from, table)),
                    [] => from.first().and_then(|table| name(&table.relation)),
                };
                ("DELETE", "removes", target, &delete.delete_token)
            }
            _ => return ControlFlow::<()>::Continue(()),
        };
        if let Some(target) = target {
            found.push((
                format!(
                    "`{keyword}` without `WHERE` {verb} every row of `{target}`: add a `WHERE`, or `WHERE true` to mean it"
                ),
                token.0.span,
            ));
        }
        ControlFlow::Continue(())
    });
    found
}

/// The table `written` names among `from`: its alias's table, else itself.
fn aliased(from: &[TableWithJoins], written: &ObjectName) -> String {
    let last = written.0.last().and_then(|part| part.as_ident());
    let relations = from.iter().flat_map(|table| {
        std::iter::once(&table.relation).chain(table.joins.iter().map(|join| &join.relation))
    });
    for relation in relations {
        if let TableFactor::Table {
            name,
            alias: Some(alias),
            ..
        } = relation
        {
            if last.is_some_and(|ident| ident.value == alias.name.value) {
                return name.to_string();
            }
        }
    }
    written.to_string()
}

fn name(relation: &TableFactor) -> Option<String> {
    match relation {
        TableFactor::Table { name, .. } => Some(name.to_string()),
        _ => None,
    }
}
