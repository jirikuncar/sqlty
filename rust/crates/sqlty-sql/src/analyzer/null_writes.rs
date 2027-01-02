use std::cell::LazyCell;

use sqlparser::ast::{
    Assignment, CastKind, Expr, Merge, MergeAction, MergeClauseKind, MergeInsertExpr,
    MergeInsertKind, MergeUpdateExpr, MergeUpdateKind, ObjectName, Query, SetExpr, SetOperator,
    Spanned, TableWithJoins, Value,
};

use super::ast::as_written;
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::dml::source_names;
use super::facts::{Facts, Learned};
use super::names::{object_name, table_key};
use super::sources::{table_scope, Scope};
use super::writes::{assigned_values, written_rows, WRITE};
use crate::column::{all_nullable, Column, Nulls, Origin};
use crate::ddl::RowEvents;
use crate::diagnostics::{Diagnostics, NameDiagnostic};
use crate::rule_patterns::{given, judged, NOT_NULL, NULL, NULLABLE};

impl Analyzer<'_> {
    pub(super) fn null_checked(&self, table: &ObjectName) -> RowEvents {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) || !self.judges_names() {
            return RowEvents::default();
        }
        let triggers = self.schema.row_triggers(&table_key(table, self.dialect));
        RowEvents {
            insert: !triggers.insert,
            update: !triggers.update,
        }
    }

    pub(super) fn check_inserted_nulls(
        &self,
        table: &ObjectName,
        listed: &[Option<String>],
        source: &Query,
        columns: Option<&[Column]>,
    ) -> Learned {
        let mut rows = Vec::new();
        written_rows(&source.body, &mut rows);
        let mut non_null = vec![!rows.is_empty(); listed.len()];
        let read = |at: usize| {
            columns
                .and_then(|columns| columns.get(at))
                .map_or(Nulls::UNKNOWN, Column::nulls)
        };
        let branches = LazyCell::new(|| self.branch_nulls(source));
        for (branch, row) in rows.into_iter().enumerate() {
            for (at, (column, value)) in listed.iter().zip(row).enumerate() {
                let nulls = || match (source.body.as_ref(), read(at)) {
                    (SetExpr::Values(_), _) => self.nullability(value, &Scope::new(), &self.facts),
                    (SetExpr::Select(_), read) => read,
                    (_, read) if read.null != Origin::Query => read,
                    _ => (branches.get(branch))
                        .and_then(|nulls| nulls.get(at))
                        .map_or(Nulls::UNKNOWN, |nulls| *nulls),
                };
                non_null[at] &= self.check_null_write(table, column.as_deref(), value, nulls);
            }
        }
        let excluded = |(column, non_null): (&Option<String>, bool)| {
            let column = column.as_deref().filter(|_| non_null)?;
            Some(("excluded".to_string(), self.column_key(column).into_owned()))
        };
        Learned::columns(listed.iter().zip(non_null).filter_map(excluded).collect())
    }

    fn branch_nulls(&self, source: &Query) -> Vec<Vec<Nulls>> {
        let mut quiet = self.clone();
        quiet.diag = Diagnostics::default();
        let mut branches = Vec::new();
        quiet.add_query_nulls(source, &mut branches);
        branches
    }

    fn add_query_nulls(&self, query: &Query, into: &mut Vec<Vec<Nulls>>) {
        match &query.with {
            Some(with) => {
                let Ok(inner) = self.with_ctes(with, None, |_, _| {});
                inner.add_branch_nulls(&query.body, into);
            }
            None => self.add_branch_nulls(&query.body, into),
        }
    }

    #[recursive::recursive]
    fn add_branch_nulls(&self, body: &SetExpr, into: &mut Vec<Vec<Nulls>>) {
        match body {
            SetExpr::SetOperation {
                op, left, right, ..
            } => {
                let first = into.len();
                self.add_branch_nulls(left, into);
                match op {
                    SetOperator::Union => self.add_branch_nulls(right, into),
                    SetOperator::Intersect => {
                        let Ok(right) = self.set_columns(right, None);
                        let right = right.unwrap_or_default();
                        for row in into.iter_mut().skip(first) {
                            for (nulls, column) in row.iter_mut().zip(&right) {
                                *nulls = all_nullable([*nulls, column.nulls()]);
                            }
                        }
                    }
                    _ => {}
                }
            }
            SetExpr::Query(query) => self.add_query_nulls(query, into),
            SetExpr::Select(select) => {
                let mut rows = Vec::new();
                written_rows(body, &mut rows);
                if !rows.is_empty() {
                    let Ok(columns) = self.select_columns(select, None);
                    into.push(columns.iter().map(Column::nulls).collect());
                }
            }
            SetExpr::Values(values) => {
                let of = |value| self.nullability(value, &Scope::new(), &self.facts);
                into.extend(values.rows.iter().map(|row| row.iter().map(of).collect()));
            }
            _ => {}
        }
    }

    pub(super) fn check_assigned_nulls(
        &self,
        table: &ObjectName,
        assignments: &[Assignment],
        (analyzer, scope, condition): (&Analyzer, &Scope, Option<&Expr>),
        known: Facts,
    ) {
        let learned = condition.map(|cond| analyzer.learn(cond, true, scope));
        let facts = known.and(learned.unwrap_or_default());
        for (column, value) in assigned_values(assignments) {
            let column = self.target_name(column);
            let nulls = || analyzer.known_nulls(value, scope, &facts);
            self.check_null_write(table, column.as_deref(), value, nulls);
        }
    }

    fn known_nulls(&self, value: &Expr, scope: &Scope, facts: &Facts) -> Nulls {
        let mut reader = self.clone();
        reader.facts = facts.clone();
        reader.nullability(value, scope, facts)
    }

    pub(super) fn check_merge_nulls(&self, merge: &Merge, name: &ObjectName) {
        let checked = self.null_checked(name);
        if checked == RowEvents::default() {
            return;
        }
        let source = [TableWithJoins {
            relation: merge.source.clone(),
            joins: Vec::new(),
        }];
        let Ok((reader, mut read)) = self.scope_of(&source);
        table_scope(&merge.table, self.dialect)
            .into_iter()
            .for_each(|target| read.push(target));
        let matched = reader.learn(&merge.on, true, &read);
        let joined = reader.matched_facts(reader.joined_facts(&source), &source, &read);
        let mut unmatched = self.facts.clone();
        unmatched.join(source_names(&source));
        let mut skipped: Vec<(&MergeClauseKind, Facts)> = Vec::new();
        for clause in &merge.clauses {
            let kind = by_target(&clause.clause_kind);
            let at = skipped.iter().position(|(seen, _)| *seen == kind);
            let at = at.unwrap_or_else(|| {
                let facts = match kind {
                    MergeClauseKind::NotMatchedBySource => &unmatched,
                    _ => &joined,
                };
                skipped.push((kind, facts.clone()));
                skipped.len() - 1
            });
            let mut facts = skipped[at].1.clone();
            if let Some(cond) = &clause.predicate {
                facts = facts.with(reader.learn(cond, true, &read));
                let learned = reader.learn_not_true(cond, &read, &skipped[at].1);
                skipped[at].1 = skipped[at].1.with(learned);
            }
            if *kind == MergeClauseKind::Matched {
                facts = facts.with(matched.clone());
            }
            let check = |column: Option<&str>, value: &Expr| {
                let nulls = || reader.known_nulls(value, &read, &facts);
                self.check_null_write(name, column, value, nulls);
            };
            match &clause.action {
                MergeAction::Update(MergeUpdateExpr {
                    kind: MergeUpdateKind::Set(assignments),
                    ..
                }) if checked.update => {
                    for (column, value) in assigned_values(assignments) {
                        check(self.target_name(column).as_deref(), value);
                    }
                }
                MergeAction::Insert(MergeInsertExpr {
                    columns,
                    kind: MergeInsertKind::Values(values),
                    ..
                }) if checked.insert => {
                    let listed = self.listed(name, columns);
                    for row in &values.rows {
                        for (column, value) in listed.iter().zip(row.iter()) {
                            check(column.as_deref(), value);
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn check_null_write(
        &self,
        table: &ObjectName,
        column: Option<&str>,
        value: &Expr,
        nulls: impl FnOnce() -> Nulls,
    ) -> bool {
        let key = table_key(table, self.dialect);
        let column = column.and_then(|column| self.schema.column(&key, column).flatten());
        let null = is_null(value);
        let origin = match null {
            true => Origin::Query,
            false => nulls().null,
        };
        let written = origin == Origin::Nobody;
        let Some(column) = column.filter(|column| column.not_null && !written) else {
            return written;
        };
        let have = NOT_NULL | given(NULL, null) | given(NULLABLE, !null && origin == Origin::Query);
        let named = || {
            let value = (!null).then(|| as_written(value));
            let column = format!("{}.{}", object_name(table), column.ident);
            [column, value.unwrap_or_default()]
        };
        if let Some(found) = judged(&WRITE, have, named, &|_, _| ()) {
            let _at = self.diag.at(value.span());
            self.diag.warn(NameDiagnostic {
                table: Some(key.to_string()),
                column: Some(column.ident.clone()),
                ..NameDiagnostic::matched(found)
            });
        }
        false
    }
}

fn by_target(kind: &MergeClauseKind) -> &MergeClauseKind {
    match kind {
        MergeClauseKind::NotMatched => &MergeClauseKind::NotMatchedByTarget,
        kind => kind,
    }
}

fn is_null(value: &Expr) -> bool {
    match value {
        Expr::Value(value) => value.value == Value::Null,
        Expr::Nested(inner) => is_null(inner),
        Expr::Cast {
            kind: CastKind::DoubleColon | CastKind::Cast,
            expr,
            ..
        } => is_null(expr),
        _ => false,
    }
}
