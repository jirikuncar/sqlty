use std::rc::Rc;

use sqlparser::ast::{Query, SelectItem, SetExpr, Statement};

use super::context::{Analyzer, Explained};
use super::dialect::SqlDialect;
use super::dml::returning;
use super::inference::RuleRef;
use super::input::parser_input;
use super::preprocess::parse_input;
use super::SchemaData;

/// The rules of a result column: the one that gave its type and the one that gave its
/// nullability, when an inference rule did.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ColumnRules {
    /// The result column's name, as in `analyze_select`.
    pub name: String,
    /// The rule that gave the column's type.
    pub type_rule: Option<RuleRef>,
    /// The rule that decided whether the column can be NULL.
    pub nullability_rule: Option<RuleRef>,
}

/// The inference rules behind each result column of `sql`, in the order of
/// [`analyze_select`](super::analyze_select)'s columns; `None` when it returns no rows or
/// doesn't parse. A column the rules did not type (a column reference, a cast, a set
/// operation) has none.
///
/// `SELECT SUM(id::INT)` names `postgres.aggregate.sum-integers` for its type, and
/// `SELECT id` names no rule. A reference that cites several products keeps only the
/// dialect's part, unless it does not cite the dialect.
pub fn explain_select(
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
) -> Option<Vec<ColumnRules>> {
    let (dialect, schema) = super::route(sql, dialect, schema);
    let dialect = SqlDialect::from_name(dialect);
    let input = parser_input(sql, dialect);
    let stmt = parse_input(input.text(), dialect)?.into_iter().next()?;
    let mut analyzer = Analyzer::new(
        schema.unwrap_or_else(|| crate::analyzer::empty(dialect)),
        dialect,
    );
    let explained = Explained::default();
    analyzer.explain = Some(Rc::clone(&explained));
    analyzer.source = super::api::text_source(&input.source, dialect);
    let columns = analyzer.statement_columns(&stmt, None).ok()??;
    let items = result_items(&stmt);
    let explained = explained.borrow();
    let oldest = analyzer.schema.server().oldest;
    let rules = items.and_then(|items| explained.get(&(items.as_ptr() as usize)));
    Some(
        columns
            .into_iter()
            .enumerate()
            .map(|(i, column)| {
                let (type_rule, nullability_rule) = rules
                    .and_then(|rules| rules.get(i).copied())
                    .unwrap_or_default();
                ColumnRules {
                    name: column.name,
                    type_rule: type_rule.map(|rule| rule.for_server(dialect, oldest)),
                    nullability_rule: nullability_rule.map(|rule| rule.for_server(dialect, oldest)),
                }
            })
            .collect(),
    )
}

pub(super) fn result_items(stmt: &Statement) -> Option<&[SelectItem]> {
    match stmt {
        Statement::Query(query) => top_projection(query),
        _ => returning(stmt),
    }
}

fn top_projection(query: &Query) -> Option<&[SelectItem]> {
    match query.body.as_ref() {
        SetExpr::Select(select) => Some(&select.projection),
        SetExpr::Query(inner) => top_projection(inner),
        SetExpr::Insert(stmt)
        | SetExpr::Update(stmt)
        | SetExpr::Delete(stmt)
        | SetExpr::Merge(stmt) => returning(stmt),
        _ => None,
    }
}
