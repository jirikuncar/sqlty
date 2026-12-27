use std::borrow::Cow;

use sqlparser::ast::{
    Assignment, AssignmentTarget, Expr, FromTable, ObjectName, SelectItem, SetExpr, SetOperator,
    Statement, TableFactor, TableWithJoins,
};
use sqlparser::tokenizer::Span;

use super::ast::{always_holds, strip};
use super::context::Analyzer;
use super::names::table_key;
use crate::catalog::fold;
use crate::rule_patterns::{
    class, follow, given, known, Candidate, Known, Match, ANY, TRUE_BY_ACCIDENT,
};

pub(super) const WRITE: [Known; 4] = [known("write"), ANY, known("="), ANY];

pub(super) fn whole_table(stmt: &Statement) -> Option<(Vec<Match>, Span)> {
    const UPDATE: &[Known] = &[known("query"), known("update")];
    const DELETE: &[Known] = &[known("query"), known("delete"), known("from")];
    let (known, token, selection, from, deleted) = match stmt {
        Statement::Update(update) if update.limit.is_none() => {
            let from = std::slice::from_ref(&update.table);
            (UPDATE, &update.update_token, &update.selection, from, None)
        }
        Statement::Delete(delete) if delete.limit.is_none() => {
            let (FromTable::WithFromKeyword(from) | FromTable::WithoutKeyword(from)) = &delete.from;
            let deleted = delete.tables.first();
            let selection = &delete.selection;
            (
                DELETE,
                &delete.delete_token,
                selection,
                from.as_slice(),
                deleted,
            )
        }
        _ => return None,
    };
    let state = follow(known.iter().map(|(_, class)| *class)).after(0);
    let holds = |expr| always_holds(expr, false) && !matches!(strip(expr), Expr::Value(_));
    let (state, have) = match selection {
        Some(expr) => (
            state.after(class("where")).after(0),
            given(TRUE_BY_ACCIDENT, holds(expr)),
        ),
        None => (state, 0),
    };
    if !state.matched(have) {
        return None;
    }
    let mut words: Vec<Cow<str>> = known.iter().map(|(word, _)| (*word).into()).collect();
    words.push(target(from, deleted)?.into());
    words.extend(
        selection
            .iter()
            .flat_map(|expr| ["where".into(), expr.to_string().into()]),
    );
    let found = state.matches(&Candidate::new(words, have)).collect();
    Some((found, token.0.span))
}

fn target(from: &[TableWithJoins], deleted: Option<&ObjectName>) -> Option<String> {
    match (deleted, &from.first()?.relation) {
        (Some(table), _) => Some(aliased(from, table)),
        (None, TableFactor::Table { name, .. }) => Some(name.to_string()),
        _ => None,
    }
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
