//! What the relation names of a statement stand for, for highlighting: a schema table or
//! view, a CTE, an alias where it is defined, the schema that qualifies a table, and the
//! columns an `INSERT` lists or an `UPDATE` sets. Column references in expressions are named by the analyzer
//! as it resolves them ([`Analyzer::resolve_reference`](super::query::Analyzer)), and the
//! strings it compares or writes them with that their known values hold.

use std::ops::ControlFlow;

use rustc_hash::FxHashSet;
use sqlparser::ast::{
    AssignmentTarget, BinaryOperator, Expr, InTarget, Insert, ObjectName, Query, Statement,
    TableAlias, TableFactor, TableObject, TableWithJoins, Update, Value as SqlValue, ValueWithSpan,
    Visit, Visitor,
};
use sqlparser::tokenizer::Span;

use super::complete::{Candidate, CandidateKind, PLACEHOLDER};
use super::dialect::SqlDialect;
use super::names::table_key;
use super::query::Analyzer;
use super::scope::Scope;
use crate::catalog::{fold, folded, Lookup};
use crate::highlight::Highlight;
use crate::values::Value;

impl Analyzer<'_> {
    /// Names the strings that `expr` compares a column with and the column's known values
    /// hold: `'paid'` in `status = 'paid'`, `'paid' <> status` or `status IN ('paid')`.
    pub(super) fn name_compared_members(&self, expr: &Expr, scope: &Scope) {
        if !self.diag.members_wanted() {
            return;
        }
        match expr {
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq | BinaryOperator::NotEq,
                right,
            } => {
                self.name_members_of(left, [&**right], scope);
                self.name_members_of(right, [&**left], scope);
            }
            Expr::In {
                expr,
                target: InTarget::List(list),
                ..
            } => self.name_members_of(expr, list, scope),
            _ => {}
        }
    }

    fn name_members_of<'e>(
        &self,
        column: &Expr,
        constants: impl IntoIterator<Item = &'e Expr>,
        scope: &Scope,
    ) {
        let values = matches!(column, Expr::Identifier(_) | Expr::CompoundIdentifier(_))
            .then(|| self.resolve_column(column, scope))
            .flatten()
            .and_then(|typed| typed.values);
        self.name_members(values.as_deref().unwrap_or_default(), constants);
    }

    /// Names `value`, written to `column` of `table`, an enum member when the column holds it.
    pub(super) fn name_written_members(
        &self,
        table: &ObjectName,
        column: Option<&str>,
        value: &Expr,
    ) {
        if !self.diag.members_wanted() {
            return;
        }
        let key = table_key(table, self.dialect);
        let values = column
            .and_then(|column| self.schema.column(&key, column).flatten())
            .and_then(|column| column.values.as_deref());
        self.name_members(values.unwrap_or_default(), [value]);
    }

    /// Names each string of `constants` that `values` hold as an enum member; the completion
    /// placeholder among them completes to the strings of `values`.
    fn name_members<'e>(&self, values: &[Value], constants: impl IntoIterator<Item = &'e Expr>) {
        constants
            .into_iter()
            .filter_map(|constant| match constant {
                Expr::Value(ValueWithSpan {
                    value: SqlValue::SingleQuotedString(text),
                    span,
                }) => Some((text, span)),
                _ => None,
            })
            .inspect(|(text, _)| {
                if text.as_str() == PLACEHOLDER {
                    self.diag
                        .probe(|| values.iter().filter_map(value_candidate).collect());
                }
            })
            .filter(|(text, _)| {
                values
                    .iter()
                    .any(|value| matches!(value, Value::Str(held) if held == *text))
            })
            .for_each(|(_, span)| self.diag.name(*span, Highlight::EnumMember));
    }
}

fn value_candidate(value: &Value) -> Option<Candidate> {
    let Value::Str(text) = value else {
        return None;
    };
    Some(Candidate {
        label: text.replace('\'', "''"),
        kind: CandidateKind::Value,
        detail: None,
        sql_type: None,
        nullable: None,
        description: None,
    })
}

/// The names `stmt` defines or reads relations by, one pass over its tree.
pub(super) fn relation_names(
    stmt: &Statement,
    schema: &Lookup<'_>,
    dialect: SqlDialect,
) -> Vec<(Span, Highlight)> {
    let mut visitor = Names {
        schema,
        dialect,
        ctes: FxHashSet::default(),
        found: Vec::new(),
    };
    let _ = stmt.visit(&mut visitor);
    visitor.found
}

struct Names<'s, 'c> {
    schema: &'s Lookup<'c>,
    dialect: SqlDialect,
    /// The CTEs defined so far, folded: a CTE is defined before the queries that read it.
    ctes: FxHashSet<String>,
    found: Vec<(Span, Highlight)>,
}

impl Names<'_, '_> {
    /// What the relation `name` is, when the query or the schema defines it.
    fn relation(&self, name: &ObjectName) -> Option<Highlight> {
        if let [part] = name.0.as_slice() {
            let ident = part.as_ident()?;
            if self.ctes.contains(&fold(ident, self.dialect)) {
                return Some(Highlight::Variable { declaration: false });
            }
        }
        let key = table_key(name, self.dialect);
        if self.schema.view(&key).is_some() {
            Some(Highlight::View)
        } else if self.schema.defines(&key) {
            Some(Highlight::Table)
        } else {
            None
        }
    }

    fn declared(&mut self, alias: &TableAlias) {
        self.found
            .push((alias.name.span, Highlight::Variable { declaration: true }));
    }
}

impl Visitor for Names<'_, '_> {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        for cte in query.with.iter().flat_map(|with| &with.cte_tables) {
            self.ctes.insert(fold(&cte.alias.name, self.dialect));
            self.declared(&cte.alias);
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, name: &ObjectName) -> ControlFlow<()> {
        let Some(kind) = self.relation(name) else {
            return ControlFlow::Continue(());
        };
        let parts = name.0.iter().rev().filter_map(|part| part.as_ident());
        self.found.extend(
            parts
                .zip([kind, Highlight::Schema])
                .map(|(part, kind)| (part.span, kind)),
        );
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, factor: &TableFactor) -> ControlFlow<()> {
        let alias = match factor {
            TableFactor::Table { alias, .. }
            | TableFactor::Derived { alias, .. }
            | TableFactor::TableFunction { alias, .. }
            | TableFactor::Function { alias, .. }
            | TableFactor::UNNEST { alias, .. }
            | TableFactor::JsonTable { alias, .. }
            | TableFactor::NestedJoin { alias, .. } => alias.as_ref(),
            _ => None,
        };
        if let Some(alias) = alias {
            self.declared(alias);
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_statement(&mut self, stmt: &Statement) -> ControlFlow<()> {
        let (table, columns): (_, Vec<&ObjectName>) = match stmt {
            Statement::Insert(Insert {
                table: TableObject::TableName(table),
                columns,
                ..
            }) => (table, columns.iter().collect()),
            Statement::Update(Update {
                table:
                    TableWithJoins {
                        relation: TableFactor::Table { name, .. },
                        ..
                    },
                assignments,
                ..
            }) => (
                name,
                assignments
                    .iter()
                    .flat_map(|assignment| match &assignment.target {
                        AssignmentTarget::ColumnName(column) => std::slice::from_ref(column),
                        AssignmentTarget::Tuple(columns) => columns.as_slice(),
                    })
                    .collect(),
            ),
            _ => return ControlFlow::Continue(()),
        };
        let key = table_key(table, self.dialect);
        let known = columns
            .into_iter()
            .filter_map(|column| column.0.last()?.as_ident())
            .filter(|ident| {
                matches!(
                    self.schema.column(&key, &folded(ident, self.dialect)),
                    Some(Some(_))
                )
            })
            .map(|ident| (ident.span, Highlight::Column { deprecated: false }));
        self.found.extend(known);
        ControlFlow::Continue(())
    }
}
