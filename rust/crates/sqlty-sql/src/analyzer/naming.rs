use std::ops::ControlFlow;

use rustc_hash::FxHashSet;
use sqlparser::ast::{
    AssignmentTarget, BinaryOperator, Expr, Ident, InTarget, Insert, ObjectName, ObjectNamePart,
    Query, Statement, TableAlias, TableFactor, TableObject, TableWithJoins, Update,
    Value as SqlValue, ValueWithSpan, Visit, Visitor,
};
use sqlparser::tokenizer::Span;

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::inference::function_rules;
use super::names::table_key;
use super::sources::Scope;
use super::SchemaColumn;
use crate::catalog::{fold, folded, Lookup};
use crate::editor::{Candidate, CandidateKind, PLACEHOLDER};
use crate::highlight::Highlight;
use crate::values::Value;

impl Analyzer<'_> {
    pub(super) fn builtin_name(&self, name: &ObjectName) -> String {
        if let [ObjectNamePart::Identifier(only)] = name.0.as_slice() {
            if only.quote_style.is_none() {
                return only.value.to_uppercase();
            }
        }
        let idents: Vec<&Ident> = name.0.iter().filter_map(|part| part.as_ident()).collect();
        if !matches!(self.dialect, SqlDialect::Postgres(_)) {
            return match idents.as_slice() {
                [only] => only.value.to_uppercase(),
                _ => name.to_string().to_uppercase(),
            };
        }
        let (bare, extension) = match idents.as_slice() {
            [only] => (only, false),
            [schema, last] => match fold(schema, self.dialect).as_str() {
                "pg_catalog" => (last, false),
                schema if self.schema.has_extension_schema(schema) => (last, true),
                _ => return name.to_string().to_uppercase(),
            },
            _ => return name.to_string().to_uppercase(),
        };
        let folded = fold(bare, self.dialect);
        if extension
            && !function_rules(&folded.to_uppercase())
                .iter()
                .any(|rule| rule.extension != 0)
        {
            return name.to_string().to_uppercase();
        }
        if folded == folded.to_lowercase() {
            folded.to_uppercase()
        } else {
            format!("\"{folded}\"")
        }
    }

    pub(super) fn display_name(&self, name: &ObjectName) -> String {
        if !matches!(self.dialect, SqlDialect::Postgres(_)) {
            return name.to_string().to_lowercase();
        }
        let parts: Vec<String> = name
            .0
            .iter()
            .filter_map(|part| part.as_ident())
            .map(|ident| {
                let folded = fold(ident, self.dialect);
                if folded == folded.to_lowercase() {
                    folded
                } else {
                    format!("\"{folded}\"")
                }
            })
            .collect();
        parts.join(".")
    }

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
            .and_then(|column| column.values.as_deref().map(|set| &**set));
        self.name_members(values.unwrap_or_default(), [value]);
    }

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
    ctes: FxHashSet<String>,
    found: Vec<(Span, Highlight)>,
}

impl Names<'_, '_> {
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

impl SchemaColumn {
    pub(super) fn output_name(&self) -> String {
        let ident = self.ident.as_str();
        let unquoted =
            [('"', '"'), ('`', '`'), ('[', ']')]
                .into_iter()
                .find_map(|(open, close)| {
                    let inner = ident.strip_prefix(open)?.strip_suffix(close)?;
                    Some(inner.replace(&format!("{close}{close}"), &close.to_string()))
                });
        unquoted.unwrap_or_else(|| ident.to_string())
    }
}
