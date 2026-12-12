use sqlparser::ast::{
    Assignment, AssignmentTarget, FromTable, Insert, MergeAction, MergeUpdateExpr, MergeUpdateKind,
    ObjectName, Spanned, Statement, TableFactor, TableObject,
};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::names::{object_name, table_key};
use crate::catalog::{ViewKind, ViewWrites};
use crate::ddl::ViewEvents;
use crate::diagnostics::Rule;

#[derive(Clone, Copy)]
enum Write {
    Insert,
    Update,
    Delete,
}

impl Write {
    fn verb(self) -> &'static str {
        match self {
            Write::Insert => "insert into",
            Write::Update => "update",
            Write::Delete => "delete from",
        }
    }

    fn keyword(self) -> &'static str {
        match self {
            Write::Insert => "INSERT",
            Write::Update => "UPDATE",
            Write::Delete => "DELETE",
        }
    }

    fn handled_by(self, events: ViewEvents) -> bool {
        match self {
            Write::Insert => events.insert,
            Write::Update => events.update,
            Write::Delete => events.delete,
        }
    }
}

impl Analyzer<'_> {
    pub(super) fn check_view_writes(&self, stmt: &Statement) {
        if !matches!(self.dialect, SqlDialect::Postgres(_) | SqlDialect::Sqlite)
            || !self.judges_names()
        {
            return;
        }
        let Some(target) = target(stmt) else {
            return;
        };
        let Some(view) = self.schema.view_writes(&table_key(target, self.dialect)) else {
            return;
        };
        let _at = self.diag.at(target.span());
        let name = object_name(target);
        let merge = matches!(stmt, Statement::Merge(_));
        let handled = |write: Write| {
            write.handled_by(view.triggers) || (!merge && write.handled_by(view.rules))
        };
        for (write, columns) in self.writes(stmt) {
            if let Some(message) = self.rejected(view, &name, write, &columns, handled(write)) {
                self.diag.record(Rule::RejectedQuery, message);
            }
        }
    }

    fn writes(&self, stmt: &Statement) -> Vec<(Write, Vec<String>)> {
        let named = |columns: &mut dyn Iterator<Item = &ObjectName>| -> Vec<String> {
            columns
                .filter_map(|column| self.target_name(column))
                .collect()
        };
        let assigned = |assignments: &[Assignment]| -> Vec<String> {
            named(
                &mut assignments
                    .iter()
                    .flat_map(|assignment| match &assignment.target {
                        AssignmentTarget::ColumnName(column) => std::slice::from_ref(column),
                        AssignmentTarget::Tuple(columns) => columns.as_slice(),
                    }),
            )
        };
        match stmt {
            Statement::Insert(insert) => vec![(Write::Insert, named(&mut insert.columns.iter()))],
            Statement::Update(update) => vec![(Write::Update, assigned(&update.assignments))],
            Statement::Merge(merge) => {
                let clauses = merge
                    .clauses
                    .iter()
                    .filter_map(|clause| match &clause.action {
                        MergeAction::Insert(insert) => {
                            Some((Write::Insert, named(&mut insert.columns.iter())))
                        }
                        MergeAction::Update(MergeUpdateExpr {
                            kind: MergeUpdateKind::Set(assignments),
                            ..
                        }) => Some((Write::Update, assigned(assignments))),
                        MergeAction::Delete { .. } => Some((Write::Delete, Vec::new())),
                        _ => None,
                    });
                clauses.collect()
            }
            _ => vec![(Write::Delete, Vec::new())],
        }
    }

    fn rejected(
        &self,
        view: &ViewWrites,
        name: &str,
        write: Write,
        columns: &[String],
        handled: bool,
    ) -> Option<String> {
        let verb = write.verb();
        let keyword = write.keyword();
        match (&view.kind, self.dialect) {
            (ViewKind::Materialized, _) => Some(format!(
                "{} cannot change materialized view `{name}`",
                self.dialect.database()
            )),
            _ if handled => None,
            (_, SqlDialect::Sqlite) => Some(format!(
                "SQLite cannot {verb} view `{name}`: it has no `INSTEAD OF {keyword}` trigger"
            )),
            (ViewKind::ReadOnly, _) => Some(format!(
                "{} cannot {verb} view `{name}`: it is not automatically updatable and has no `INSTEAD OF {keyword}` trigger",
                self.dialect.database()
            )),
            (ViewKind::Updatable { base, expressions }, _) => {
                let column = columns.iter().find(|column| expressions.contains(column))?;
                Some(format!(
                    "{} cannot {verb} column `{column}` of view `{name}`: it is an expression, not a column of `{base}`",
                    self.dialect.database()
                ))
            }
            (ViewKind::Unknown, _) => None,
        }
    }
}

fn target(stmt: &Statement) -> Option<&ObjectName> {
    let relation = match stmt {
        Statement::Insert(Insert {
            table: TableObject::TableName(name),
            ..
        }) => return Some(name),
        Statement::Update(update) if update.table.joins.is_empty() => &update.table.relation,
        Statement::Delete(delete) if delete.tables.is_empty() => {
            let (FromTable::WithFromKeyword(from) | FromTable::WithoutKeyword(from)) = &delete.from;
            match from.as_slice() {
                [only] if only.joins.is_empty() => &only.relation,
                _ => return None,
            }
        }
        Statement::Merge(merge) => &merge.table,
        _ => return None,
    };
    match relation {
        TableFactor::Table { name, .. } => Some(name),
        _ => None,
    }
}
