use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_statements, Assignment, AssignmentTarget, Expr, FromTable, ObjectName, SelectItem,
    SetExpr, SetOperator, Statement, TableFactor, TableWithJoins,
};
use sqlparser::tokenizer::Span;

use super::ast::{always_holds, strip};
use super::context::Analyzer;
use super::names::{object_name, table_key};
use crate::catalog::fold;

pub(super) fn missing_where(stmt: &Statement) -> Vec<(String, Span)> {
    let mut found = Vec::new();
    if matches!(stmt, Statement::Explain { analyze: false, .. }) {
        return found;
    }
    let _ = visit_statements(stmt, |stmt| {
        let (keyword, verb, target, token, selection) = match stmt {
            Statement::Update(update) if update.limit.is_none() => {
                let target = name(&update.table.relation);
                let selection = &update.selection;
                ("UPDATE", "changes", target, &update.update_token, selection)
            }
            Statement::Delete(delete) if delete.limit.is_none() => {
                let (FromTable::WithFromKeyword(from) | FromTable::WithoutKeyword(from)) =
                    &delete.from;
                let target = match &delete.tables[..] {
                    [table, ..] => Some(aliased(from, table)),
                    [] => from.first().and_then(|table| name(&table.relation)),
                };
                let selection = &delete.selection;
                ("DELETE", "removes", target, &delete.delete_token, selection)
            }
            _ => return ControlFlow::<()>::Continue(()),
        };
        let message = match (selection, target) {
            (None, Some(target)) => format!(
                "`{keyword}` without `WHERE` {verb} every row of `{target}`: add a `WHERE`, or `WHERE true` to mean it"
            ),
            (Some(expr), Some(target))
                if always_holds(expr, false) && !matches!(strip(expr), Expr::Value(_)) =>
            {
                format!(
                    "`WHERE {expr}` always holds, so `{keyword}` {verb} every row of `{target}`: fix the `WHERE`, or write `WHERE true` to mean it"
                )
            }
            _ => return ControlFlow::Continue(()),
        };
        found.push((message, token.0.span));
        ControlFlow::Continue(())
    });
    found
}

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

impl Analyzer<'_> {
    pub(super) fn listed(&self, table: &ObjectName, columns: &[ObjectName]) -> Vec<Option<String>> {
        if columns.is_empty() {
            let table = self.schema.table(&table_key(table, self.dialect));
            let visible = table.into_iter().flatten().filter(|c| !c.invisible);
            return visible.map(|column| Some(column.name.clone())).collect();
        }
        columns
            .iter()
            .map(|column| self.target_name(column))
            .collect()
    }

    pub(super) fn target_name(&self, column: &ObjectName) -> Option<String> {
        let ident = column.0.last().and_then(|part| part.as_ident())?;
        Some(fold(ident, self.dialect))
    }
}

pub(super) fn assigned_names(assignments: &[Assignment]) -> Vec<String> {
    assignments
        .iter()
        .filter_map(|assignment| match &assignment.target {
            AssignmentTarget::ColumnName(column) => Some(object_name(column)),
            AssignmentTarget::Tuple(_) => None,
        })
        .collect()
}

pub(super) fn assigned_values(
    assignments: &[Assignment],
) -> impl Iterator<Item = (&ObjectName, &Expr)> {
    assignments.iter().flat_map(|assignment| {
        let targets = match &assignment.target {
            AssignmentTarget::ColumnName(column) => std::slice::from_ref(column),
            AssignmentTarget::Tuple(columns) => columns.as_slice(),
        };
        let values = match &assignment.value {
            Expr::Tuple(values) => values.iter().collect(),
            Expr::Nested(value) => vec![value.as_ref()],
            value => vec![value],
        };
        let matched = targets.len() == values.len();
        targets.iter().zip(values).filter(move |_| matched)
    })
}

pub(super) fn written_rows<'q>(body: &'q SetExpr, into: &mut Vec<Vec<&'q Expr>>) {
    match body {
        SetExpr::Values(values) => into.extend(values.rows.iter().map(|row| row.iter().collect())),
        SetExpr::SetOperation {
            op, left, right, ..
        } => {
            written_rows(left, into);
            if *op == SetOperator::Union {
                written_rows(right, into);
            }
        }
        SetExpr::Query(query) => written_rows(&query.body, into),
        body => {
            let items: Option<Vec<&Expr>> = body
                .as_select()
                .into_iter()
                .flat_map(|select| &select.projection)
                .map(|item| match item {
                    SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } => {
                        Some(expr)
                    }
                    _ => None,
                })
                .collect();
            into.extend(items);
        }
    }
}
