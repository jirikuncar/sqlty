use std::collections::{HashMap, HashSet};

use sqlparser::ast::{
    Expr, FromTable, GroupByExpr, Ident, Insert, JoinConstraint, JoinOperator, LimitClause,
    OnConflictAction, OnInsert, Query, Select, SelectItem, SetExpr, SqliteOnConflict, Statement,
    TableFactor, TableWithJoins, Value,
};

use super::ast::{conjuncts, strip};
use super::context::Analyzer;
use super::dml::dml_scope;
use super::fanout::pins;
use super::grouping::has_aggregate;
use super::sources::Scope;
use super::{Inferred, SqlDialect};
use crate::catalog::fold;

/// How many rows a statement returns.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rows {
    /// Exactly one: an aggregate without `GROUP BY`, `VALUES` of one row, `SELECT` without `FROM`.
    One,
    /// None or one: a key fixed by the conditions, or `LIMIT 1`.
    AtMostOne,
    /// Any number: the keys of every relation are known, and some relation's are not fixed.
    Many,
    /// Not known: a relation without known keys, a set operation, a CTE.
    Unknown,
}

impl Rows {
    fn at_most_one(self) -> Self {
        match self {
            Rows::One | Rows::AtMostOne => Rows::AtMostOne,
            _ => self,
        }
    }

    fn limited(self, limit: Option<u64>) -> Self {
        match limit {
            Some(0 | 1) => Rows::AtMostOne,
            _ => self,
        }
    }
}

#[derive(Default)]
struct Pins {
    fixed: Vec<(usize, String)>,
    follows: Vec<(usize, (usize, String))>,
}

impl Analyzer<'_> {
    pub(super) fn statement_rows(&self, stmt: &Statement) -> Inferred<Rows> {
        Ok(match stmt {
            Statement::Query(query) => self.query_rows(query)?,
            Statement::Insert(insert) => self.insert_rows(insert)?,
            Statement::Update(update) if update.from.is_none() && update.table.joins.is_empty() => {
                self.target_rows(stmt, update.selection.as_ref())
            }
            Statement::Delete(delete)
                if delete.using.is_none()
                    && delete.tables.is_empty()
                    && matches!(&delete.from,
                        FromTable::WithFromKeyword(from) | FromTable::WithoutKeyword(from)
                            if from.len() == 1 && from[0].joins.is_empty()) =>
            {
                let rows = self.target_rows(stmt, delete.selection.as_ref());
                rows.limited(delete.limit.as_ref().and_then(count))
            }
            _ => Rows::Unknown,
        })
    }

    fn query_rows(&self, query: &Query) -> Inferred<Rows> {
        if query.with.is_some() || !query.pipe_operators.is_empty() {
            return Ok(Rows::Unknown);
        }
        let rows = match query.body.as_ref() {
            SetExpr::Select(select) => self.select_rows(select)?,
            SetExpr::Query(inner) => self.query_rows(inner)?,
            SetExpr::Values(values) if values.rows.len() == 1 => Rows::One,
            SetExpr::Values(_) => Rows::Many,
            _ => Rows::Unknown,
        };
        let limit = match &query.limit_clause {
            Some(LimitClause::LimitOffset { limit, .. }) => limit.as_ref().and_then(count),
            Some(LimitClause::OffsetCommaLimit { limit, .. }) => count(limit),
            None => None,
        };
        let fetch = query
            .fetch
            .as_ref()
            .filter(|fetch| !fetch.with_ties && !fetch.percent)
            .map(|fetch| fetch.quantity.as_ref().map_or(Some(1), count));
        let offset = matches!(
            &query.limit_clause,
            Some(
                LimitClause::LimitOffset {
                    offset: Some(_),
                    ..
                } | LimitClause::OffsetCommaLimit { .. }
            )
        );
        let rows = if offset { rows.at_most_one() } else { rows };
        Ok(rows.limited(limit).limited(fetch.flatten()))
    }

    fn select_rows(&self, select: &Select) -> Inferred<Rows> {
        if self.set_returning_items(&select.projection) > 0 {
            return Ok(Rows::Unknown);
        }
        let group_by = match &select.group_by {
            GroupByExpr::Expressions(keys, modifiers) if modifiers.is_empty() => keys.as_slice(),
            _ => return Ok(Rows::Unknown),
        };
        if group_by
            .iter()
            .any(|key| matches!(key, Expr::Rollup(_) | Expr::Cube(_) | Expr::GroupingSets(_)))
        {
            return Ok(Rows::Unknown);
        }
        let aggregating = select.having.as_ref().is_some_and(has_aggregate)
            || select.projection.iter().any(|item| {
                matches!(item, SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. }
                    if has_aggregate(expr))
            });
        if group_by.is_empty() && aggregating {
            return Ok(match select.having {
                Some(_) => Rows::AtMostOne,
                None => Rows::One,
            });
        }
        if select.from.is_empty() {
            return Ok(match select.selection {
                Some(_) => Rows::AtMostOne,
                None => Rows::One,
            });
        }
        if select.from.iter().any(|table| {
            std::iter::once(&table.relation)
                .chain(table.joins.iter().map(|join| &join.relation))
                .any(|factor| matches!(factor, TableFactor::NestedJoin { .. }))
        }) {
            return Ok(Rows::Unknown);
        }
        let (analyzer, scope) = self.scope_of(&select.from)?;
        Ok(analyzer.pinned(&select.from, select.selection.as_ref(), group_by, &scope))
    }

    fn pinned(
        &self,
        from: &[TableWithJoins],
        selection: Option<&Expr>,
        group_by: &[Expr],
        scope: &Scope,
    ) -> Rows {
        let mut pins = Pins::default();
        let mut at = 0;
        for table in from {
            at += 1;
            for join in &table.joins {
                let (constraint, outer) = match &join.join_operator {
                    JoinOperator::Join(c) | JoinOperator::Inner(c) | JoinOperator::CrossJoin(c) => {
                        (c, false)
                    }
                    JoinOperator::Left(c) | JoinOperator::LeftOuter(c) => (c, true),
                    _ => return Rows::Unknown,
                };
                match constraint {
                    JoinConstraint::On(on) => {
                        for conjunct in conjuncts(on) {
                            self.add_pin(conjunct, scope, outer.then_some(at), &mut pins);
                        }
                    }
                    JoinConstraint::Using(columns) => {
                        let idents = columns
                            .iter()
                            .filter_map(|name| name.0.last().and_then(|part| part.as_ident()));
                        for ident in idents {
                            let column = fold(ident, self.dialect);
                            let Some(left) = (0..at).find(|&i| {
                                self.column_of(
                                    &Expr::CompoundIdentifier(vec![
                                        Ident::new(scope[i].reference.clone()),
                                        ident.clone(),
                                    ]),
                                    scope,
                                )
                                .is_some()
                            }) else {
                                return Rows::Unknown;
                            };
                            pins.follows.push((left, (at, column.clone())));
                            if !outer {
                                pins.follows.push((at, (left, column)));
                            }
                        }
                    }
                    JoinConstraint::None => {}
                    JoinConstraint::Natural | JoinConstraint::UsingAlias(..) => {
                        return Rows::Unknown
                    }
                }
                at += 1;
            }
        }
        for conjunct in selection.into_iter().flat_map(conjuncts) {
            self.add_pin(conjunct, scope, None, &mut pins);
        }
        self.resolve(scope, &pins, group_by)
    }

    fn key_column(&self, expr: &Expr, scope: &Scope) -> Option<(usize, String)> {
        let (node, column) = self.column_of(expr, scope)?;
        match (self.dialect, column.as_str()) {
            (SqlDialect::Sqlite, "oid" | "_rowid_") => Some((node, "rowid".to_string())),
            _ => Some((node, column)),
        }
    }

    fn add_pin(&self, conjunct: &Expr, scope: &Scope, outer: Option<usize>, pins: &mut Pins) {
        let Expr::BinaryOp {
            left,
            op: sqlparser::ast::BinaryOperator::Eq,
            right,
        } = strip(conjunct)
        else {
            return;
        };
        let keeps = |node: usize| outer.is_none_or(|right| right == node);
        match (self.key_column(left, scope), self.key_column(right, scope)) {
            (Some(a), Some(b)) if a.0 != b.0 => {
                if keeps(b.0) {
                    pins.follows.push((a.0, b.clone()));
                }
                if keeps(a.0) {
                    pins.follows.push((b.0, a));
                }
            }
            (Some(column), None) if keeps(column.0) && pins_value(right, scope, column.0) => {
                pins.fixed.push(column);
            }
            (None, Some(column)) if keeps(column.0) && pins_value(left, scope, column.0) => {
                pins.fixed.push(column);
            }
            _ => {}
        }
    }

    fn resolve(&self, scope: &Scope, pins: &Pins, group_by: &[Expr]) -> Rows {
        let mut keys = Vec::with_capacity(scope.len());
        for source in scope {
            match self.keys_of(source.table.named()) {
                Some(mut found) => {
                    if self.dialect == SqlDialect::Sqlite {
                        found.push(vec!["rowid".to_string()]);
                    }
                    keys.push(found);
                }
                None => return Rows::Unknown,
            }
        }
        let mut known: HashSet<(usize, &str)> =
            pins.fixed.iter().map(|(n, c)| (*n, c.as_str())).collect();
        let mut follows: HashMap<usize, Vec<(usize, &str)>> = HashMap::new();
        for (from, (n, c)) in &pins.follows {
            follows.entry(*from).or_default().push((*n, c.as_str()));
        }
        let fixes = |node: usize, known: &HashSet<(usize, &str)>| {
            keys[node]
                .iter()
                .any(|key| key.iter().all(|c| known.contains(&(node, c.as_str()))))
        };
        let mut one = vec![false; scope.len()];
        let mut queue: Vec<usize> = (0..scope.len()).filter(|&n| fixes(n, &known)).collect();
        for &node in &queue {
            one[node] = true;
        }
        while let Some(from) = queue.pop() {
            for &(node, column) in follows.get(&from).into_iter().flatten() {
                known.insert((node, column));
                if !one[node] && fixes(node, &known) {
                    one[node] = true;
                    queue.push(node);
                }
            }
        }
        let grouped_by_fixed = !group_by.is_empty()
            && group_by.iter().all(|key| {
                self.key_column(key, scope)
                    .is_some_and(|(node, column)| known.contains(&(node, column.as_str())))
            });
        if grouped_by_fixed || one.iter().all(|&known| known) {
            Rows::AtMostOne
        } else {
            Rows::Many
        }
    }

    fn insert_rows(&self, insert: &Insert) -> Inferred<Rows> {
        let rows = match &insert.source {
            None => Rows::One,
            Some(source) => self.query_rows(source)?,
        };
        let skips = insert.ignore
            || matches!(insert.or, Some(SqliteOnConflict::Ignore))
            || matches!(&insert.on, Some(OnInsert::OnConflict(conflict))
            if match &conflict.action {
                OnConflictAction::DoNothing => true,
                OnConflictAction::DoUpdate(update) => update.selection.is_some(),
            });
        Ok(if skips { rows.at_most_one() } else { rows })
    }

    fn target_rows(&self, stmt: &Statement, selection: Option<&Expr>) -> Rows {
        let scope = dml_scope(stmt, self.dialect);
        let mut pins = Pins::default();
        for conjunct in selection.into_iter().flat_map(conjuncts) {
            self.add_pin(conjunct, &scope, None, &mut pins);
        }
        self.resolve(&scope, &pins, &[])
    }
}

fn pins_value(value: &Expr, scope: &Scope, node: usize) -> bool {
    pins(value, &scope[node].reference)
}

fn count(expr: &Expr) -> Option<u64> {
    match strip(expr) {
        Expr::Value(value) => match &value.value {
            Value::Number(n, _) => n.parse().ok(),
            _ => None,
        },
        _ => None,
    }
}
