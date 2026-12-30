use std::collections::HashSet;
use std::rc::Rc;

use rustc_hash::FxHashMap;
use std::ops::ControlFlow;

use sqlparser::ast::{
    Assignment, AssignmentTarget, Expr, FromTable, Ident, Merge, MergeAction, MergeClauseKind,
    ObjectName, OnConflict, OnConflictAction, OnInsert, OutputClause, Parens, Query, SelectItem,
    SelectItemQualifiedWildcardKind, SetExpr, Statement, TableFactor, TableObject, TableWithJoins,
    UpdateTableFromKind, Visit, Visitor,
};
use sqlparser::tokenizer::Span;

use super::ast::{is_do_select, selects_into};
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::narrowing::inner_conditions;
use super::sources::{relation_name, relations, table_scope, Scope, Source, Table};
use super::writes::{assigned_values, written_rows};

use super::facts::Facts;
use super::facts::Learned;
use super::names::{object_name, table_key};
use super::operand_types::untyped_string;
use crate::catalog::fold;
use crate::column::Nullability;
use crate::ddl::RowEvents;
use crate::diagnostics::{Diagnostics, NameDiagnostic, Related, Rule};
use crate::rule_patterns::{judged, Given, UNLISTED};

pub(super) fn statement_returns_rows(stmt: &Statement) -> bool {
    match stmt {
        Statement::Query(query) => match query.body.as_ref() {
            SetExpr::Insert(inner)
            | SetExpr::Update(inner)
            | SetExpr::Delete(inner)
            | SetExpr::Merge(inner) => statement_returns_rows(inner),
            body => !selects_into(body),
        },
        _ => returning(stmt).is_some(),
    }
}

pub(super) fn returning(stmt: &Statement) -> Option<&[SelectItem]> {
    let items = match stmt {
        Statement::Insert(insert) => &insert.returning,
        Statement::Update(update) => &update.returning,
        Statement::Delete(delete) => &delete.returning,
        Statement::Merge(merge) => {
            return match &merge.output {
                Some(OutputClause::Returning { select_items, .. }) if !select_items.is_empty() => {
                    Some(select_items)
                }
                _ => None,
            };
        }
        _ => return None,
    };
    items.as_deref().filter(|items| !items.is_empty())
}

pub(super) fn row_versions(
    stmt: &Statement,
    dialect: SqlDialect,
) -> Vec<(&'static str, bool, Span)> {
    let Some(items) = returning(stmt).filter(|_| matches!(dialect, SqlDialect::Postgres(_))) else {
        return Vec::new();
    };
    let read: Vec<(&str, Span)> = ["old", "new"]
        .into_iter()
        .filter_map(|version| Some((version, reads_row(items, version)?)))
        .collect();
    if read.is_empty() {
        return Vec::new();
    }
    let merged = merge_source(stmt);
    let from = [joined_tables(stmt), merged.as_deref(), multi_table(stmt)];
    let named: Vec<String> = dml_scope(stmt, dialect)
        .iter()
        .map(|source| source.reference.clone())
        .chain(
            from.into_iter()
                .flatten()
                .flat_map(relations)
                .filter_map(relation_name),
        )
        .collect();
    let merging = |inserts: bool| match stmt {
        Statement::Merge(merge) => merge.clauses.iter().any(|clause| {
            matches!(
                (&clause.action, inserts),
                (MergeAction::Insert(_), true) | (MergeAction::Delete { .. }, false)
            )
        }),
        _ => false,
    };
    let old_null = matches!(stmt, Statement::Insert(_)) || merging(true);
    let new_null = matches!(stmt, Statement::Delete(_)) || merging(false);
    read.into_iter()
        .filter(|(version, _)| !named.iter().any(|name| name == version))
        .map(|(version, span)| {
            let null = if version == "old" { old_null } else { new_null };
            (version, null, span)
        })
        .collect()
}

fn reads_row(items: &[SelectItem], version: &str) -> Option<Span> {
    let row = |ident: &Ident| {
        ident
            .value
            .eq_ignore_ascii_case(version)
            .then_some(ident.span)
    };
    let mut found = None;
    for item in items {
        if let SelectItem::QualifiedWildcard(SelectItemQualifiedWildcardKind::ObjectName(name), _) =
            item
        {
            found = found.or(match name.0.as_slice() {
                [only] => only.as_ident().and_then(row),
                _ => None,
            });
        }
        let _ = item.visit(&mut FindRow {
            row: &row,
            found: &mut found,
        });
    }
    found
}

struct FindRow<'a, F> {
    row: &'a F,
    found: &'a mut Option<Span>,
}

impl<F: Fn(&Ident) -> Option<Span>> Visitor for FindRow<'_, F> {
    type Break = ();

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if let Expr::CompoundIdentifier(parts) = expr {
            if let [qualifier, _] = parts.as_slice() {
                *self.found = self.found.or((self.row)(qualifier));
            }
        }
        ControlFlow::Continue(())
    }
}

pub(super) fn merge_source(stmt: &Statement) -> Option<Vec<TableWithJoins>> {
    match stmt {
        Statement::Merge(merge) => Some(vec![TableWithJoins {
            relation: merge.source.clone(),
            joins: Vec::new(),
        }]),
        _ => None,
    }
}

pub(super) fn unmatched_sources(stmt: &Statement, dialect: SqlDialect) -> Vec<String> {
    let Statement::Merge(merge) = stmt else {
        return Vec::new();
    };
    let by_source = merge.clauses.iter().any(|clause| {
        clause.clause_kind == MergeClauseKind::NotMatchedBySource
            && !matches!(clause.action, MergeAction::DoNothing { .. })
    });
    if !by_source {
        return Vec::new();
    }
    table_scope(&merge.source, dialect)
        .into_iter()
        .map(|source| source.reference)
        .collect()
}

pub(super) fn joined_tables(stmt: &Statement) -> Option<&[TableWithJoins]> {
    match stmt {
        Statement::Update(update) => update.from.as_ref().map(|from| match from {
            UpdateTableFromKind::BeforeSet(tables) | UpdateTableFromKind::AfterSet(tables) => {
                tables.as_slice()
            }
        }),
        Statement::Delete(delete) => delete.using.as_deref(),
        _ => None,
    }
}

fn multi_table(stmt: &Statement) -> Option<&[TableWithJoins]> {
    match stmt {
        Statement::Update(update) if !update.table.joins.is_empty() => {
            Some(std::slice::from_ref(&update.table))
        }
        Statement::Delete(delete) => match &delete.from {
            FromTable::WithFromKeyword(tables) | FromTable::WithoutKeyword(tables)
                if tables.len() > 1 || tables.iter().any(|table| !table.joins.is_empty()) =>
            {
                Some(tables)
            }
            _ => None,
        },
        _ => None,
    }
}

pub(super) fn dml_scope(stmt: &Statement, dialect: SqlDialect) -> Scope {
    match stmt {
        Statement::Insert(insert) => match &insert.table {
            TableObject::TableName(name) => {
                let reference = insert.table_alias.as_ref().map_or_else(
                    || object_name(name),
                    |alias| alias.alias.value.to_lowercase(),
                );
                vec![Source::named(
                    reference,
                    table_key(name, dialect).into_owned(),
                )]
                .into()
            }
            _ => Scope::new(),
        },
        Statement::Update(update) => {
            let mut scope = table_scope(&update.table.relation, dialect);
            if update.from.is_some() || !update.table.joins.is_empty() {
                scope.push(other_sources());
            }
            scope
        }
        Statement::Merge(merge) => {
            let mut scope = table_scope(&merge.table, dialect);
            scope.push(other_sources());
            scope
        }
        Statement::Delete(delete) => {
            let mut scope = match &delete.from {
                FromTable::WithFromKeyword(tables) | FromTable::WithoutKeyword(tables) => tables
                    .first()
                    .map(|table| table_scope(&table.relation, dialect))
                    .unwrap_or_default(),
            };
            if delete.using.is_some() {
                scope.push(other_sources());
            }
            scope
        }
        _ => Scope::new(),
    }
}

impl Analyzer<'_> {
    pub(super) fn with_row_versions(mut self, stmt: &Statement, target: Option<Table>) -> Self {
        let Some(Table::Named(key)) = target else {
            return self;
        };
        let versions = row_versions(stmt, self.dialect);
        if versions.is_empty() {
            return self;
        }
        let rows = versions
            .iter()
            .map(|(version, ..)| Source::named((*version).to_string(), key.clone()));
        self.outer = Rc::new(rows.chain(self.outer.iter().cloned()).collect());
        self.facts.join(
            versions
                .into_iter()
                .filter(|(_, null, _)| *null)
                .map(|(version, ..)| version.to_string())
                .collect(),
        );
        self
    }

    pub(super) fn written_facts(&self, stmt: &Statement, scope: &Scope) -> Facts {
        let mut quiet = self.clone();
        quiet.diag = Diagnostics::default();
        let Some(target) = scope.first().map(|source| source.reference.clone()) else {
            return self.facts.clone();
        };
        let key = scope.first().and_then(|source| source.table.named());
        let triggers = key.map_or_else(RowEvents::default, |key| self.schema.row_triggers(key));
        let triggered = match stmt {
            Statement::Insert(insert) => {
                triggers.insert
                    || triggers.update
                        && matches!(
                            &insert.on,
                            Some(OnInsert::OnConflict(OnConflict {
                                action: OnConflictAction::DoUpdate(update),
                                ..
                            })) if !is_do_select(update)
                        )
            }
            Statement::Update(_) => triggers.update,
            _ => false,
        };
        if triggered {
            return self.facts.clone();
        }
        let selection = match stmt {
            Statement::Update(update) => update.selection.as_ref(),
            Statement::Delete(delete) => delete.selection.as_ref(),
            _ => None,
        };
        let learned =
            selection.map_or_else(Learned::default, |cond| quiet.learn(cond, true, scope));
        let seen = self.facts.with(learned.clone());
        let kept = match stmt {
            Statement::Update(update) => {
                let set: Vec<(String, String)> = update
                    .assignments
                    .iter()
                    .flat_map(|assignment| match &assignment.target {
                        AssignmentTarget::ColumnName(column) => vec![column],
                        AssignmentTarget::Tuple(columns) => columns.iter().collect(),
                    })
                    .filter_map(|column| column.0.last().and_then(|part| part.as_ident()))
                    .map(|ident| (target.clone(), fold(ident, self.dialect)))
                    .collect();
                self.facts.with(learned.without(&set))
            }
            _ => seen.clone(),
        };
        let non_null = |nullability| nullability == Nullability::NonNull;
        let written: Vec<String> = match stmt {
            Statement::Insert(insert) => {
                let table = key
                    .and_then(|key| self.schema.table(key))
                    .unwrap_or_default();
                let columns: Vec<String> = if insert.columns.is_empty() {
                    table
                        .iter()
                        .filter(|c| !c.invisible)
                        .map(|c| c.ident.clone())
                        .collect()
                } else {
                    insert
                        .columns
                        .iter()
                        .filter_map(|column| column.0.last().and_then(|part| part.as_ident()))
                        .map(|ident| ident.value.clone())
                        .collect()
                };
                let values = insert
                    .source
                    .as_deref()
                    .map(|source| quiet.query_columns(source, None).ok().flatten());
                let written = match &values {
                    None => Some(0),
                    Some(values) => values.as_ref().map(Vec::len),
                };
                let listed: Option<Vec<String>> = if insert.columns.is_empty() {
                    written.map(|count| {
                        table
                            .iter()
                            .filter(|c| !c.invisible)
                            .take(count)
                            .map(|c| c.name.clone())
                            .collect()
                    })
                } else {
                    Some(
                        insert
                            .columns
                            .iter()
                            .filter_map(|column| column.0.last().and_then(|part| part.as_ident()))
                            .map(|ident| fold(ident, self.dialect))
                            .collect(),
                    )
                };
                let defaulted = listed.into_iter().flat_map(|listed| {
                    table
                        .iter()
                        .filter(move |c| !listed.contains(&c.name))
                        .filter(|c| {
                            c.default.as_ref().is_some_and(|default| {
                                non_null(quiet.nullability(
                                    default,
                                    &Scope::new(),
                                    &Facts::default(),
                                ))
                            })
                        })
                        .map(|c| c.name.clone())
                });
                let inserted: Vec<String> = columns
                    .into_iter()
                    .zip(values.flatten().unwrap_or_default())
                    .filter(|(_, value)| non_null(value.nullability))
                    .map(|(column, _)| column)
                    .chain(defaulted)
                    .collect();
                match &insert.on {
                    None
                    | Some(OnInsert::OnConflict(OnConflict {
                        action: OnConflictAction::DoNothing,
                        ..
                    })) => inserted,
                    Some(OnInsert::OnConflict(OnConflict {
                        action: OnConflictAction::DoUpdate(update),
                        ..
                    })) => {
                        let mut upsert = scope.clone();
                        let table = key.unwrap_or_default().to_string();
                        upsert.push(Source::named("excluded".to_string(), table));
                        let excluded = inserted
                            .iter()
                            .map(|column| {
                                let key = quiet.column_key(column);
                                ("excluded".to_string(), key)
                            })
                            .collect();
                        let facts = self.facts.with(Learned::columns(excluded));
                        update
                            .assignments
                            .iter()
                            .filter_map(|assignment| match &assignment.target {
                                AssignmentTarget::ColumnName(column) => column
                                    .0
                                    .last()
                                    .and_then(|part| part.as_ident())
                                    .filter(|_| {
                                        non_null(quiet.nullability(
                                            &assignment.value,
                                            &upsert,
                                            &facts,
                                        ))
                                    })
                                    .map(|ident| ident.value.clone()),
                                AssignmentTarget::Tuple(_) => None,
                            })
                            .filter(|column| inserted.contains(column))
                            .collect()
                    }
                    Some(_) => Vec::new(),
                }
            }
            Statement::Update(update) => update
                .assignments
                .iter()
                .filter_map(|assignment| match &assignment.target {
                    AssignmentTarget::ColumnName(column) => column
                        .0
                        .last()
                        .and_then(|part| part.as_ident())
                        .filter(|_| non_null(quiet.nullability(&assignment.value, scope, &seen)))
                        .map(|ident| fold(ident, self.dialect)),
                    AssignmentTarget::Tuple(_) => None,
                })
                .collect(),
            _ => Vec::new(),
        };
        let columns = written
            .iter()
            .map(|column| (target.clone(), quiet.column_key(column)))
            .collect();
        kept.with(Learned::columns(columns))
    }

    pub(super) fn dml_names(&self, stmt: &Statement) {
        if !self.diag.enabled() {
            return;
        }
        let scope = dml_scope(stmt, self.dialect);
        for source in &scope {
            self.check_table(&source.table, None);
        }
        self.check_tenant_dml(stmt);
        self.check_view_writes(stmt);
        let multi = multi_table(stmt);
        let (analyzer, scope) = match (multi, joined_tables(stmt)) {
            (None, None) => (self.clone(), scope),
            (multi, from) => {
                let tables: Vec<TableWithJoins> =
                    multi.into_iter().chain(from).flatten().cloned().collect();
                let Ok((analyzer, joined)) = self.scope_of(&tables);
                let targets = scope.iter().filter(|source| {
                    multi.is_none() && !matches!(source.table, Table::ExtraSources)
                });
                (analyzer, targets.cloned().chain(joined).collect())
            }
        };
        let check = |expr| analyzer.check_references(expr, &scope);
        match stmt {
            Statement::Insert(insert) => {
                let values = |source: &Query| {
                    insert.returning.is_none()
                        && source.with.is_none()
                        && matches!(source.body.as_ref(), SetExpr::Values(_))
                };
                let reader = match self.dialect {
                    SqlDialect::MySql(_) => self.correlated(&scope),
                    _ => self.clone(),
                };
                if let (Some(SetExpr::Values(rows)), false) = (
                    insert.source.as_ref().map(|source| source.body.as_ref()),
                    insert.columns.is_empty() && self.dialect != SqlDialect::Sqlite,
                ) {
                    self.check_counted_rows(rows);
                }
                let source_columns = (insert.source.as_deref())
                    .filter(|s| self.types_values() || !values(s))
                    .map(|source| match values(source) {
                        true => reader.query_columns(source, None),
                        false => self.query_columns(source, None),
                    });
                if let TableObject::TableName(name) = &insert.table {
                    let assigned: Vec<ObjectName> = assigned_columns(&insert.assignments);
                    let columns = if insert.columns.is_empty() {
                        &assigned
                    } else {
                        &insert.columns
                    };
                    self.check_target_columns(name, columns);
                    let checked = self.null_checked(name);
                    let mut excluded = Learned::default();
                    if let Some(source) = insert.source.as_deref() {
                        let listed = self.listed(name, &insert.columns);
                        if checked.insert {
                            let inserted = source_columns.as_ref().and_then(|c| c.as_ref().ok());
                            let inserted = inserted.and_then(Option::as_deref);
                            excluded = self.check_inserted_nulls(name, &listed, source, inserted);
                        }
                        let mut rows = Vec::new();
                        written_rows(&source.body, &mut rows);
                        if let SetExpr::Values(values) = source.body.as_ref() {
                            let alone = source.with.is_none()
                                && source.order_by.is_none()
                                && source.limit_clause.is_none()
                                && source.fetch.is_none();
                            self.check_inserted_input(name, &listed, &values.rows, alone);
                        }
                        for row in rows {
                            for (column, value) in listed.iter().zip(row) {
                                self.check_written_value(name, column.as_deref(), value);
                                self.name_written_members(name, column.as_deref(), value);
                            }
                        }
                    }
                    let widths = insert_widths(insert, source_columns.as_ref());
                    if insert.columns.is_empty() && insert.assignments.is_empty() {
                        self.check_implicit_columns(name, widths.as_deref());
                    } else {
                        let set: Vec<String> = columns
                            .iter()
                            .filter_map(|column| column.0.last().and_then(|part| part.as_ident()))
                            .map(|ident| fold(ident, self.dialect))
                            .collect();
                        self.check_missing_columns(name, &set);
                        if !insert.columns.is_empty() {
                            self.check_value_count(name, columns.len(), widths.as_deref());
                        }
                    }
                    if let Some(OnInsert::OnConflict(on_conflict)) = &insert.on {
                        self.check_conflict_target(name, on_conflict);
                    }
                    if let (Some(OnInsert::OnConflict(on_conflict)), SqlDialect::Postgres(_)) =
                        (&insert.on, self.dialect)
                    {
                        if let OnConflictAction::DoUpdate(update) = &on_conflict.action {
                            let set: Vec<ObjectName> = assigned_columns(&update.assignments);
                            self.check_target_columns(name, &set);
                            self.check_assigned_values(name, &update.assignments);
                            let mut upsert = scope.clone();
                            upsert.push(Source::named(
                                "excluded".to_string(),
                                table_key(name, self.dialect).into_owned(),
                            ));
                            let check = |expr| analyzer.check_references(expr, &upsert);
                            let assigned = |a| analyzer.check_assigned(a, &upsert);
                            update.assignments.iter().for_each(assigned);
                            update.selection.iter().for_each(check);
                            if checked.update {
                                let conditions: Vec<_> = update.selection.iter().collect();
                                let read = (&analyzer, &upsert, conditions.as_slice());
                                self.check_assigned_nulls(
                                    name,
                                    &update.assignments,
                                    read,
                                    excluded,
                                );
                            }
                        }
                    }
                }
            }
            Statement::Update(update) => {
                let targets: Vec<ObjectName> = assigned_columns(&update.assignments);
                if multi.is_some() {
                    let exprs = targets.iter().filter_map(|target| {
                        let mut idents = idents(target)?;
                        Some(match idents.len() {
                            1 => Expr::Identifier(idents.remove(0)),
                            _ => Expr::CompoundIdentifier(idents),
                        })
                    });
                    exprs.for_each(|expr| analyzer.check_written(&expr, &scope));
                } else if let TableFactor::Table { name, .. } = &update.table.relation {
                    self.check_target_columns(name, &targets);
                    self.check_assigned_values(name, &update.assignments);
                    if self.null_checked(name).update {
                        let mut conditions = joined_tables(stmt)
                            .map(inner_conditions)
                            .unwrap_or_default();
                        conditions.extend(&update.selection);
                        let read = (&analyzer, &scope, conditions.as_slice());
                        self.check_assigned_nulls(
                            name,
                            &update.assignments,
                            read,
                            Learned::default(),
                        );
                    }
                }
                let assigned = |a| analyzer.check_assigned(a, &scope);
                update.assignments.iter().for_each(assigned);
                update.selection.iter().for_each(check);
                let written = |selection| analyzer.check_written_rows(selection, &scope);
                update.selection.iter().for_each(written);
                let unmatched = |selection| analyzer.check_unmatched(selection, &scope);
                update.selection.iter().for_each(unmatched);
            }
            Statement::Merge(
                merge @ Merge {
                    table: TableFactor::Table { name, .. },
                    ..
                },
            ) => self.check_merge_nulls(merge, name),
            Statement::Delete(delete) => {
                delete.selection.iter().for_each(check);
                let written = |selection| analyzer.check_written_rows(selection, &scope);
                delete.selection.iter().for_each(written);
                let unmatched = |selection| analyzer.check_unmatched(selection, &scope);
                delete.selection.iter().for_each(unmatched);
            }
            _ => {}
        }
    }

    fn check_value_count(&self, table: &ObjectName, count: usize, widths: Option<&[usize]>) {
        if !self.judges_names() {
            return;
        }
        if let Some(&width) = widths.into_iter().flatten().find(|&&width| width != count) {
            self.record_value_count(table, width, count);
        }
    }

    fn check_implicit_columns(&self, table: &ObjectName, widths: Option<&[usize]>) {
        if !self.judges_names() {
            return;
        }
        let (Some(known), Some(widths)) =
            (self.schema.table(&table_key(table, self.dialect)), widths)
        else {
            return;
        };
        let visible: Vec<String> = known
            .iter()
            .filter(|column| !column.invisible)
            .map(|column| column.name.clone())
            .collect();
        let fits = |width: usize| {
            width == visible.len()
                || width == 0
                || (matches!(self.dialect, SqlDialect::Postgres(_)) && width < visible.len())
        };
        match widths.iter().find(|&&width| !fits(width)) {
            Some(&width) => self.record_value_count(table, width, visible.len()),
            None => widths
                .iter()
                .min()
                .into_iter()
                .for_each(|&width| self.check_missing_columns(table, &visible[..width])),
        }
    }

    fn record_value_count(&self, table: &ObjectName, width: usize, count: usize) {
        self.diag.record(
            Rule::InsertValueCount,
            format!(
                "INSERT into `{}` gives {width} value{} for {count} column{}",
                object_name(table),
                if width == 1 { "" } else { "s" },
                if count == 1 { "" } else { "s" },
            ),
        );
    }

    fn check_missing_columns(&self, table: &ObjectName, set: &[String]) {
        if !self.judges_names() {
            return;
        }
        let Some(known) = self.schema.table(&table_key(table, self.dialect)) else {
            return;
        };
        let set: HashSet<&str> = set.iter().map(String::as_str).collect();
        for column in known {
            if column.not_null && !column.has_default && !set.contains(column.name.as_str()) {
                self.diag.record_about(
                    Rule::InsertMissingColumn,
                    format!(
                        "INSERT into `{}` leaves out `{}`, which is NOT NULL and has no default",
                        object_name(table),
                        column.ident
                    ),
                    Some(&table_key(table, self.dialect)),
                    Some(&column.ident),
                );
            }
        }
    }

    fn check_assigned_values(&self, table: &ObjectName, assignments: &[Assignment]) {
        for (column, value) in assigned_values(assignments) {
            let column = self.target_name(column);
            if let Some(text) = untyped_string(value) {
                self.check_written_input(table, column.as_deref(), text);
            }
            self.check_written_value(table, column.as_deref(), value);
            self.name_written_members(table, column.as_deref(), value);
        }
    }

    fn check_inserted_input(
        &self,
        table: &ObjectName,
        listed: &[Option<String>],
        rows: &[Parens<Vec<Expr>>],
        alone: bool,
    ) {
        for (at, column) in listed.iter().enumerate() {
            let texts = rows.iter().map(|row| row.get(at).and_then(untyped_string));
            if !alone && texts.clone().any(|text| text.is_none()) {
                continue;
            }
            for text in texts.flatten() {
                if self.check_written_input(table, column.as_deref(), text) {
                    break;
                }
            }
        }
    }

    fn check_written_input(&self, table: &ObjectName, column: Option<&str>, text: &str) -> bool {
        if !self.judges_names() {
            return false;
        }
        let key = table_key(table, self.dialect);
        column
            .and_then(|column| self.schema.column(&key, column).flatten())
            .is_some_and(|column| self.check_input(&column.sql_type, text))
    }

    fn check_written_value(&self, table: &ObjectName, column: Option<&str>, value: &Expr) {
        if !self.judges_names()
            || !matches!(self.dialect, SqlDialect::Postgres(_) | SqlDialect::Sqlite)
        {
            return;
        }
        let key = table_key(table, self.dialect);
        let Some(schema_column) = column.and_then(|c| self.schema.column(&key, c).flatten()) else {
            return;
        };
        let (Some(allowed), Some(written)) = (
            schema_column.values.as_deref(),
            crate::values::constant(value),
        ) else {
            return;
        };
        let written = self.as_compared(Some(&schema_column.sql_type), allowed, vec![written]);
        if !crate::values::excludes(allowed, &written) {
            return;
        }
        let named = || [format!("{}.{}", object_name(table), schema_column.ident)];
        let given = |value, text: &mut String| {
            let values = if value == Given::Listed {
                allowed
            } else {
                &written
            };
            text.push_str(&crate::values::spell(values, "or"));
        };
        let found = judged(&super::writes::WRITE, UNLISTED, named, &given).into_iter();
        found.for_each(|found| {
            self.diag.push(NameDiagnostic {
                table: Some(key.to_string()),
                column: Some(schema_column.ident.clone()),
                ..NameDiagnostic::matched(found)
            });
        });
    }

    fn check_repeated_targets(&self, columns: &[ObjectName]) {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) || !self.diag.enabled() {
            return;
        }
        let mut seen = FxHashMap::default();
        let idents = columns
            .iter()
            .filter_map(|column| match column.0.as_slice() {
                [part] => part.as_ident(),
                _ => None,
            });
        for ident in idents {
            let first = *seen.entry(fold(ident, self.dialect)).or_insert(ident.span);
            if first != ident.span {
                let _at = self.diag.at(ident.span);
                self.diag.record_related(
                    Rule::RejectedQuery,
                    format!(
                        "{} rejects column `{}` set more than once",
                        self.dialect.database(),
                        ident.value
                    ),
                    None,
                    vec![Related::new(
                        first,
                        format!("`{}` is first set here", ident.value),
                    )],
                );
            }
        }
    }

    fn check_target_columns(&self, table: &ObjectName, columns: &[ObjectName]) {
        self.check_repeated_targets(columns);
        self.check_columns_exist(
            table,
            columns
                .iter()
                .filter_map(|column| column.0.last().and_then(|part| part.as_ident())),
        );
    }

    pub(super) fn check_columns_exist<'i>(
        &self,
        table: &ObjectName,
        idents: impl Iterator<Item = &'i Ident>,
    ) {
        if !self.judges_names() {
            return;
        }
        let key = table_key(table, self.dialect);
        if self.schema.table(&key).is_none() {
            return;
        }
        for ident in idents {
            let name = fold(ident, self.dialect);
            if self.schema.column(&key, &name).flatten().is_none() {
                self.diag.record_about(
                    Rule::UnknownColumn,
                    format!(
                        "column `{}` does not exist in `{}`",
                        ident.value,
                        object_name(table)
                    ),
                    Some(&table_key(table, self.dialect)),
                    Some(&ident.value),
                );
            }
        }
    }
}

fn other_sources() -> Source {
    Source {
        reference: String::new(),
        table: Table::ExtraSources,
        span: Span::empty(),
        renames: None,
    }
}

fn insert_widths(
    insert: &sqlparser::ast::Insert,
    columns: Option<&super::Inferred<Option<Vec<crate::column::Column>>>>,
) -> Option<Vec<usize>> {
    let Some(source) = insert.source.as_deref() else {
        return insert.assignments.is_empty().then(|| vec![0]);
    };
    if let SetExpr::Values(values) = source.body.as_ref() {
        return Some(values.rows.iter().map(|row| row.len()).collect());
    }
    match columns {
        Some(Ok(Some(columns))) if !columns.iter().any(crate::column::Column::is_unknown_star) => {
            Some(vec![columns.len()])
        }
        _ => None,
    }
}

fn idents(name: &ObjectName) -> Option<Vec<Ident>> {
    name.0.iter().map(|part| part.as_ident().cloned()).collect()
}

fn assigned_columns(assignments: &[Assignment]) -> Vec<ObjectName> {
    assignments
        .iter()
        .flat_map(|assignment| match &assignment.target {
            AssignmentTarget::ColumnName(column) => vec![column.clone()],
            AssignmentTarget::Tuple(columns) => columns.clone(),
        })
        .collect()
}
