use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions, Expr, Ident, Join, JoinConstraint, JoinOperator, Select, TableFactor,
    TableWithJoins,
};

use crate::catalog::fold;

use super::ast::conjuncts;
use super::context::Analyzer;
use super::names::table_key;
use super::sources::{join_constraint, relation_name};

impl Analyzer<'_> {
    pub(super) fn restores_rows(&self, side: &NullableSide<'_>, select: &Select) -> bool {
        let reads = |qualifier: Option<&Ident>, column: &Ident| {
            side.tables
                .iter()
                .any(|table| self.may_read(table, qualifier, column))
        };
        let read = |expr: &Expr| {
            visit_expressions(expr, |expr| {
                let found = match expr {
                    Expr::Identifier(column) => reads(None, column),
                    Expr::CompoundIdentifier(parts) => match parts.as_slice() {
                        [.., table, column] => reads(Some(table), column),
                        _ => false,
                    },
                    _ => false,
                };
                match found {
                    true => ControlFlow::Break(()),
                    false => ControlFlow::Continue(()),
                }
            })
            .is_break()
        };
        let filters = select.selection.iter().flat_map(conjuncts);
        filters
            .filter(|filter| !matches!(filter, Expr::IsNull(_)))
            .any(read)
            || side.later.iter().any(|join| match join_constraint(join) {
                Some(JoinConstraint::On(on)) => read(on),
                Some(JoinConstraint::None) | None => false,
                Some(_) => true,
            })
    }

    fn may_read(&self, table: &TableFactor, qualifier: Option<&Ident>, column: &Ident) -> bool {
        let name = relation_name(table);
        if let Some(qualifier) = qualifier {
            return name.is_none_or(|name| name.eq_ignore_ascii_case(&qualifier.value));
        }
        let column = fold(column, self.dialect);
        let TableFactor::Table { name: written, .. } = table else {
            return true;
        };
        let key = table_key(written, self.dialect);
        name.as_ref() == Some(&column)
            || self.schema.table(&key).is_none()
            || self.schema.column(&key, &column).flatten().is_some()
    }
}

pub(super) struct NullableSide<'a> {
    pub(super) tables: Vec<&'a TableFactor>,
    later: Vec<&'a Join>,
}

pub(super) fn nullable_sides(from: &[TableWithJoins]) -> Vec<NullableSide<'_>> {
    let mut sides = Vec::new();
    for table in from {
        for (at, join) in table.joins.iter().enumerate() {
            let later = || table.joins.iter().skip(at + 1).collect();
            let (left, right) = match join.join_operator {
                JoinOperator::Left(_) | JoinOperator::LeftOuter(_) => (false, true),
                JoinOperator::Right(_) | JoinOperator::RightOuter(_) => (true, false),
                JoinOperator::FullOuter(_) => (true, true),
                _ => continue,
            };
            if left {
                let joined = table.joins.iter().take(at).map(|join| &join.relation);
                sides.push(NullableSide {
                    tables: std::iter::once(&table.relation).chain(joined).collect(),
                    later: later(),
                });
            }
            if right {
                sides.push(NullableSide {
                    tables: vec![&join.relation],
                    later: later(),
                });
            }
        }
    }
    sides
}
