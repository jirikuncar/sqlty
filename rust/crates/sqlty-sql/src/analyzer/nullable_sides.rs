use std::ops::ControlFlow;

use rustc_hash::FxHashMap;
use sqlparser::ast::{
    visit_expressions, Expr, FunctionArg, FunctionArgExpr, JoinConstraint, JoinOperator, Select,
    TableFactor,
};

use crate::catalog::fold;

use super::ast::conjuncts;
use super::context::Analyzer;
use super::functions::arg_list;
use super::names::table_key;
use super::sources::{join_constraint, relation_name};

#[derive(Default)]
struct LastReads {
    tables: FxHashMap<String, usize>,
    columns: FxHashMap<String, usize>,
    any_column: usize,
    every_table: usize,
}

impl LastReads {
    fn record(&mut self, filter: &Expr, at: usize, analyzer: &Analyzer<'_>) {
        let _ = visit_expressions(filter, |expr| {
            match expr {
                Expr::Identifier(column) => {
                    self.columns.insert(fold(column, analyzer.dialect), at);
                    self.any_column = at;
                }
                Expr::QualifiedWildcard(..) => self.every_table = at,
                Expr::Function(func) if arg_list(&func.args).iter().any(is_star) => {
                    self.every_table = at;
                }
                Expr::CompoundIdentifier(parts) => {
                    let table = parts.iter().nth_back(1);
                    self.tables
                        .extend(table.map(|table| (table.value.to_lowercase(), at)));
                }
                _ => {}
            }
            ControlFlow::<()>::Continue(())
        });
    }
}

impl Analyzer<'_> {
    pub(super) fn locked_nullable_table<'s>(
        &self,
        select: &'s Select,
        locked: impl Fn(&TableFactor) -> bool,
    ) -> Option<&'s TableFactor> {
        let joins = || select.from.iter().flat_map(|table| &table.joins);
        if !joins().any(|join| nullable(&join.join_operator) != (false, false)) {
            return None;
        }
        let mut reads = LastReads::default();
        for (at, join) in joins().enumerate() {
            match join_constraint(join) {
                Some(JoinConstraint::On(on)) => reads.record(on, at + 1, self),
                Some(JoinConstraint::None) | None => {}
                Some(_) => reads.every_table = at + 1,
            }
        }
        let filters = select.selection.iter().flat_map(conjuncts);
        for filter in filters.filter(|filter| !matches!(filter, Expr::IsNull(_))) {
            reads.record(filter, usize::MAX, self);
        }
        let mut at = 0;
        for table in &select.from {
            let mut left_read = self.last_read(&table.relation, &reads);
            let mut left_locked = Some(&table.relation).filter(|table| locked(table));
            for join in &table.joins {
                at += 1;
                let (left, right) = nullable(&join.join_operator);
                let read = self.last_read(&join.relation, &reads);
                let right_locked = Some(&join.relation).filter(|table| locked(table));
                let found = left_locked
                    .filter(|_| left && left_read <= at)
                    .or(right_locked.filter(|_| right && read <= at));
                if found.is_some() {
                    return found;
                }
                left_read = left_read.max(read);
                left_locked = left_locked.or(right_locked);
            }
        }
        None
    }

    fn last_read(&self, factor: &TableFactor, reads: &LastReads) -> usize {
        let named = relation_name(factor).map_or(usize::MAX, |name| {
            let whole_row = reads.columns.get(&name);
            let qualified = reads.tables.get(&name);
            whole_row.max(qualified).copied().unwrap_or(0)
        });
        let unqualified = match self.listed_columns(factor) {
            _ if reads.any_column == 0 => 0,
            Some(columns) => columns
                .filter_map(|column| reads.columns.get(column).copied())
                .max()
                .unwrap_or(0),
            None => reads.any_column,
        };
        named.max(unqualified).max(reads.every_table)
    }

    fn listed_columns(&self, factor: &TableFactor) -> Option<impl Iterator<Item = &str>> {
        let TableFactor::Table { name, alias, .. } = factor else {
            return None;
        };
        if alias
            .as_ref()
            .is_some_and(|alias| !alias.columns.is_empty())
        {
            return None;
        }
        let columns = self.schema.table(&table_key(name, self.dialect))?;
        Some(columns.iter().map(|column| column.name.as_str()))
    }
}

fn is_star(arg: &FunctionArg) -> bool {
    matches!(
        arg,
        FunctionArg::Unnamed(FunctionArgExpr::QualifiedWildcard(_))
    )
}

fn nullable(operator: &JoinOperator) -> (bool, bool) {
    match operator {
        JoinOperator::Left(_) | JoinOperator::LeftOuter(_) => (false, true),
        JoinOperator::Right(_) | JoinOperator::RightOuter(_) => (true, false),
        JoinOperator::FullOuter(_) => (true, true),
        _ => (false, false),
    }
}
