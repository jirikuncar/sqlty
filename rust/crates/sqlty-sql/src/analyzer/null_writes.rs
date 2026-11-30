//! `null-write` and `nullable-write`: a NULL, or a value that can be NULL, written to a
//! NOT NULL column.

use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, Assignment, CastKind, Expr, Merge, MergeAction, MergeClauseKind,
    MergeInsertExpr, MergeInsertKind, MergeUpdateExpr, MergeUpdateKind, ObjectName, Query, SetExpr,
    Spanned, TableWithJoins, Value, Visit,
};

use super::dialect::SqlDialect;
use super::dml::{assigned_values, written_rows};
use super::names::{object_name, table_key};
use super::narrowing::Learned;
use super::nullability::{Facts, Nullability};
use super::query::{Analyzer, Column};
use super::scope::{table_scope, Scope};
use crate::ddl::RowEvents;
use crate::diagnostics::{NameDiagnostic, Rule};

impl Analyzer<'_> {
    /// The statements whose writes to `table` are checked for NULL. PostgreSQL only: SQLite
    /// and MySQL fill some NOT NULL columns given NULL (a `rowid`, an `AUTO_INCREMENT`). A
    /// BEFORE row trigger may replace the value.
    pub(super) fn null_checked(&self, table: &ObjectName) -> RowEvents {
        if self.dialect != SqlDialect::Postgres || !self.judges_names() {
            return RowEvents::default();
        }
        let triggers = self.schema.row_triggers(&table_key(table, self.dialect));
        RowEvents {
            insert: !triggers.insert,
            update: !triggers.update,
        }
    }

    /// The checks of the rows `source` inserts into the `listed` columns of `table`, typed
    /// as `columns` when it is one SELECT; what they prove of `EXCLUDED`.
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
        for row in rows {
            for (at, (column, value)) in listed.iter().zip(row).enumerate() {
                // A branch of a set operation reads its own FROM, which `columns` types as a
                // whole.
                let nullability = || match (source.body.as_ref(), columns) {
                    (SetExpr::Values(_), _) => self.nullability(value, &Scope::new(), &self.facts),
                    (SetExpr::Select(select), Some(columns)) if !has_placeholder(&select.from) => {
                        columns
                            .get(at)
                            .map_or(Nullability::Unknown, |column| column.nullability)
                    }
                    _ => Nullability::Unknown,
                };
                non_null[at] &= self.check_null_write(table, column.as_deref(), value, nullability);
            }
        }
        let excluded = |(column, non_null): (&Option<String>, bool)| {
            let column = column.as_deref().filter(|_| non_null)?;
            Some(("excluded".to_string(), self.column_key(column)))
        };
        Learned::columns(listed.iter().zip(non_null).filter_map(excluded).collect())
    }

    /// The checks of `assignments` to `table`, whose values `analyzer` reads in `scope` of
    /// the tables `from`, where `selection` holds and what `known` proves.
    pub(super) fn check_assigned_nulls(
        &self,
        table: &ObjectName,
        assignments: &[Assignment],
        selection: Option<&Expr>,
        (analyzer, scope, from): (&Analyzer, &Scope, &[TableWithJoins]),
        known: Learned,
    ) {
        let learned = selection.map(|cond| analyzer.learn(cond, true, scope));
        let facts = self.facts.with(known).with(learned.unwrap_or_default());
        // A parameter's nullability is for the caller's types to tell, also through a VALUES
        // or `unnest` it fills.
        let parameters = from.iter().any(has_placeholder);
        for (column, value) in assigned_values(assignments) {
            let column = self.target_name(column);
            let nullability = || match parameters {
                true => Nullability::Unknown,
                false => analyzer.nullability(value, scope, &facts),
            };
            self.check_null_write(table, column.as_deref(), value, nullability);
        }
    }

    /// The checks of the actions of `merge` into `name`. A clause runs where its condition
    /// holds and those of the earlier clauses of its kind are not true.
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
        let parameters = has_placeholder(&merge.source);
        // What the earlier clauses of each kind leave: their conditions are not true.
        let mut skipped: Vec<(&MergeClauseKind, Facts)> = Vec::new();
        for clause in &merge.clauses {
            let kind = by_target(&clause.clause_kind);
            let at = skipped.iter().position(|(seen, _)| *seen == kind);
            let at = at.unwrap_or_else(|| {
                skipped.push((kind, self.facts.clone()));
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
                let nullability = || match parameters {
                    true => Nullability::Unknown,
                    false => reader.nullability(value, &read, &facts),
                };
                self.check_null_write(name, column, value, nullability);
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

    /// `null-write` when `value`, written to `column` of `table`, is NULL and the column is
    /// NOT NULL; `nullable-write` when its `nullability` says it can be. Whether the value
    /// is never NULL.
    fn check_null_write(
        &self,
        table: &ObjectName,
        column: Option<&str>,
        value: &Expr,
        nullability: impl FnOnce() -> Nullability,
    ) -> bool {
        let key = table_key(table, self.dialect);
        let column = column.and_then(|column| self.schema.column(&key, column).flatten());
        // Whether a parameter is NULL is for the caller's types to tell.
        let nullability = if is_null(value) {
            Nullability::Nullable
        } else if has_placeholder(value) {
            Nullability::Unknown
        } else {
            nullability()
        };
        let Some(column) = column.filter(|column| column.not_null) else {
            return nullability == Nullability::NonNull;
        };
        let target = format!("`{}.{}` is NOT NULL", object_name(table), column.ident);
        let (rule, message) = if is_null(value) {
            (
                Rule::NullWrite,
                format!("{target}, but NULL is written to it"),
            )
        } else if nullability == Nullability::Nullable {
            (
                Rule::NullableWrite,
                format!("{target}, but `{value}` can be NULL"),
            )
        } else {
            return nullability == Nullability::NonNull;
        };
        let _at = self.diag.at(value.span());
        self.diag.warn(NameDiagnostic {
            rule,
            message,
            span: None,
            replacement: None,
            table: Some(key.to_string()),
            column: Some(column.ident.clone()),
            shadowed_by: None,
            related: Vec::new(),
        });
        false
    }
}

/// `kind`, with `NOT MATCHED` as `NOT MATCHED BY TARGET`, which it means.
fn by_target(kind: &MergeClauseKind) -> &MergeClauseKind {
    match kind {
        MergeClauseKind::NotMatched => &MergeClauseKind::NotMatchedByTarget,
        kind => kind,
    }
}

/// `NULL`, also cast or in parentheses.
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

fn has_placeholder<V: Visit>(value: &V) -> bool {
    let found = visit_expressions(value, |expr| match expr {
        Expr::Value(value) if matches!(value.value, Value::Placeholder(_)) => {
            ControlFlow::Break(())
        }
        _ => ControlFlow::Continue(()),
    });
    found.is_break()
}
