//! `null-write` and `nullable-write`: a NULL, or a value that can be NULL, written to a
//! NOT NULL column.

use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, Assignment, AssignmentTarget, CastKind, Expr, Insert, Merge, MergeAction,
    MergeClauseKind, MergeInsertExpr, MergeInsertKind, MergeUpdateExpr, MergeUpdateKind,
    ObjectName, OnConflict, OnConflictAction, OnInsert, Query, SetExpr, Spanned, Statement,
    TableFactor, TableObject, TableWithJoins, Update, Value,
};

use super::dialect::SqlDialect;
use super::dml::written_rows;
use super::names::{object_name, table_key};
use super::narrowing::Learned;
use super::nullability::{Facts, Nullability};
use super::query::{Analyzer, Column};
use super::scope::{table_scope, Scope, Source};
use crate::catalog::fold;
use crate::diagnostics::{NameDiagnostic, Rule};

/// The columns an INSERT lists, folded, in the order its values come.
type Listed = Vec<Option<String>>;

impl Analyzer<'_> {
    /// The checks of the values `stmt` writes to its target. `scope` is what an UPDATE's
    /// values read, through `analyzer`; `inserted` the columns of an INSERT's query.
    /// PostgreSQL only: SQLite and MySQL fill some NOT NULL columns given NULL (a rowid, an
    /// `AUTO_INCREMENT`).
    pub(super) fn check_null_writes(
        &self,
        stmt: &Statement,
        analyzer: &Analyzer,
        scope: &Scope,
        inserted: Option<&[Column]>,
    ) {
        if self.dialect != SqlDialect::Postgres || !self.judges_names() {
            return;
        }
        match stmt {
            Statement::Insert(
                insert @ Insert {
                    table: TableObject::TableName(name),
                    ..
                },
            ) => {
                let key = table_key(name, self.dialect);
                let triggers = self.schema.row_triggers(&key);
                let listed = self.listed(&key, &insert.columns);
                let inserted = match insert.source.as_deref() {
                    Some(source) if !triggers.insert => {
                        self.check_inserted(name, &listed, source, inserted)
                    }
                    _ => Vec::new(),
                };
                if let Some(OnInsert::OnConflict(OnConflict {
                    action: OnConflictAction::DoUpdate(update),
                    ..
                })) = &insert.on
                {
                    if triggers.update {
                        return;
                    }
                    let mut upsert = scope.clone();
                    upsert.push(Source::named("excluded".to_string(), key.to_string()));
                    // `EXCLUDED` is the row the INSERT proposed.
                    let excluded = inserted
                        .into_iter()
                        .map(|column| ("excluded".to_string(), self.column_key(&column)))
                        .collect();
                    let facts = self.facts.with(Learned::columns(excluded));
                    self.check_assigned(name, &update.assignments, analyzer, &upsert, &facts);
                }
            }
            Statement::Update(
                update @ Update {
                    table:
                        TableWithJoins {
                            relation: TableFactor::Table { name, .. },
                            ..
                        },
                    ..
                },
            ) => {
                if self
                    .schema
                    .row_triggers(&table_key(name, self.dialect))
                    .update
                {
                    return;
                }
                let learned = update
                    .selection
                    .as_ref()
                    .map(|cond| analyzer.learn(cond, true, scope));
                let facts = self.facts.with(learned.unwrap_or_default());
                self.check_assigned(name, &update.assignments, analyzer, scope, &facts);
            }
            Statement::Merge(
                merge @ Merge {
                    table: TableFactor::Table { name, .. },
                    ..
                },
            ) => {
                let key = table_key(name, self.dialect);
                let triggers = self.schema.row_triggers(&key);
                let source = [TableWithJoins {
                    relation: merge.source.clone(),
                    joins: Vec::new(),
                }];
                let Ok((reader, mut read)) = self.scope_of(&source);
                table_scope(&merge.table, self.dialect)
                    .into_iter()
                    .for_each(|target| read.push(target));
                for clause in &merge.clauses {
                    match &clause.action {
                        MergeAction::Update(MergeUpdateExpr {
                            kind: MergeUpdateKind::Set(assignments),
                            ..
                        }) if !triggers.update => {
                            let matched = clause.clause_kind == MergeClauseKind::Matched;
                            let learned = matched.then(|| reader.learn(&merge.on, true, &read));
                            let facts = self.facts.with(learned.unwrap_or_default());
                            self.check_assigned(name, assignments, &reader, &read, &facts);
                        }
                        MergeAction::Insert(MergeInsertExpr {
                            columns,
                            kind: MergeInsertKind::Values(values),
                            ..
                        }) if !triggers.insert => {
                            let listed = self.listed(&key, columns);
                            for row in &values.rows {
                                for (column, value) in listed.iter().zip(row.iter()) {
                                    let nullability =
                                        || reader.nullability(value, &read, &self.facts);
                                    self.check_null_write(
                                        name,
                                        column.as_deref(),
                                        value,
                                        nullability,
                                    );
                                }
                            }
                        }
                        _ => {}
                    }
                }
            }
            _ => {}
        }
    }

    /// The folded names of `columns`, or of the visible columns of the table `key` when the
    /// list is empty.
    fn listed(&self, key: &str, columns: &[ObjectName]) -> Listed {
        if columns.is_empty() {
            let table = self.schema.table(key).into_iter().flatten();
            return table
                .filter(|column| !column.invisible)
                .map(|column| Some(column.name.clone()))
                .collect();
        }
        columns
            .iter()
            .map(|column| {
                let ident = column.0.last().and_then(|part| part.as_ident())?;
                Some(fold(ident, self.dialect))
            })
            .collect()
    }

    /// The checks of the rows `source` inserts into the `listed` columns of `table`; the
    /// columns it never writes NULL to.
    fn check_inserted(
        &self,
        table: &ObjectName,
        listed: &Listed,
        source: &Query,
        columns: Option<&[Column]>,
    ) -> Vec<String> {
        let mut rows = Vec::new();
        written_rows(&source.body, &mut rows);
        let values = matches!(source.body.as_ref(), SetExpr::Values(_));
        let columns = columns.filter(|_| !values);
        let mut non_null = vec![!rows.is_empty(); listed.len()];
        for row in &rows {
            for (at, (column, value)) in listed.iter().zip(row).enumerate() {
                let nullability = || match columns {
                    None => self.nullability(value, &Scope::new(), &self.facts),
                    Some(columns) => columns
                        .get(at)
                        .map_or(Nullability::Unknown, |column| column.nullability),
                };
                non_null[at] &= self.check_null_write(table, column.as_deref(), value, nullability);
            }
        }
        listed
            .iter()
            .zip(non_null)
            .filter_map(|(column, non_null)| column.clone().filter(|_| non_null))
            .collect()
    }

    /// The checks of each `SET column = value` and each column of `SET (a, b) = (x, y)`,
    /// whose values `analyzer` reads in `scope`, knowing `facts`.
    fn check_assigned(
        &self,
        table: &ObjectName,
        assignments: &[Assignment],
        analyzer: &Analyzer,
        scope: &Scope,
        facts: &Facts,
    ) {
        for assignment in assignments {
            let targets = match &assignment.target {
                AssignmentTarget::ColumnName(column) => std::slice::from_ref(column),
                AssignmentTarget::Tuple(columns) => columns.as_slice(),
            };
            let values = match &assignment.value {
                Expr::Tuple(values) => values.iter().collect(),
                value => vec![value],
            };
            if targets.len() != values.len() {
                continue;
            }
            for (column, value) in targets.iter().zip(values) {
                let ident = column.0.last().and_then(|part| part.as_ident());
                let column = ident.map(|ident| fold(ident, self.dialect));
                let nullability = || analyzer.nullability(value, scope, facts);
                self.check_null_write(table, column.as_deref(), value, nullability);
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

fn has_placeholder(value: &Expr) -> bool {
    let found = visit_expressions(value, |expr| match expr {
        Expr::Value(value) if matches!(value.value, Value::Placeholder(_)) => {
            ControlFlow::Break(())
        }
        _ => ControlFlow::Continue(()),
    });
    found.is_break()
}
