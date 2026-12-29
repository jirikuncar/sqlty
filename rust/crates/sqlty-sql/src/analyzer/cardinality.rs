use std::cell::LazyCell;
use std::collections::{HashMap, HashSet};
use std::ops::Range;

use sqlparser::ast::{
    BinaryOperator, Expr, FromTable, GroupByExpr, Ident, Insert, JoinConstraint, JoinOperator,
    LimitClause, ObjectName, OnConflictAction, OnInsert, Query, Select, SelectItem, SetExpr,
    SqliteOnConflict, Statement, TableFactor, TableWithJoins, Value,
};

use super::ast::{conjuncts, strip};
use super::context::Analyzer;
use super::dml::dml_scope;
use super::fanout::{join_conditions, pins};
use super::functions::is_aggregate_call;
use super::grouping::has_aggregate;
use super::misplaced_calls::{any_call, columns_read};
use super::names::table_key;
use super::nullability::aggregates;
use super::sources::{
    merged_columns, relation_name, relations, table_source, Scope, Source, Table,
};
use super::{Inferred, SqlDialect};
use crate::catalog::fold;
use crate::diagnostics::Diagnostics;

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

pub(super) struct On<'q> {
    pub(super) condition: &'q Expr,
    pub(super) limits: Range<usize>,
}

pub(super) struct Using<'q> {
    pub(super) columns: &'q [ObjectName],
    pub(super) left: Range<usize>,
    pub(super) right: usize,
    pub(super) limits: Range<usize>,
}

pub(super) struct Side {
    pub(super) reads: Vec<usize>,
    pub(super) node: usize,
}

type Scoped<'a> = fn(&Analyzer<'a>, &Select) -> Inferred<Option<(Analyzer<'a>, Scope)>>;

impl<'a> Analyzer<'a> {
    pub(super) fn statement_rows(&self, stmt: &Statement) -> Inferred<Rows> {
        Ok(match stmt {
            Statement::Query(query) => self.query_rows(query, Self::full_scope)?,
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

    pub(super) fn at_most_one(&self, query: &Query) -> bool {
        self.single_row(query)
            || matches!(
                self.query_rows(query, |analyzer, select| Ok(analyzer.plain_scope(select))),
                Ok(Rows::One | Rows::AtMostOne)
            )
    }

    #[recursive::recursive]
    pub(super) fn always_returns_a_row(&self, query: &Query) -> bool {
        let SetExpr::Select(select) = query.body.as_ref() else {
            return false;
        };
        let filtered = query.limit_clause.is_some()
            || query.fetch.is_some()
            || select.having.is_some()
            || select.qualify.is_some()
            || !groups_everything(&select.group_by);
        let filled = || match select.from.as_slice() {
            [] => true,
            [from] if from.joins.is_empty() && query.with.is_none() => {
                self.always_has_a_row(&from.relation)
            }
            _ => false,
        };
        let returns_sets = self.calls_set_returning(&select.projection)
            || self.calls_set_returning(&select.distinct)
            || self.calls_set_returning(&select.named_window)
            || self.calls_set_returning(&query.order_by);
        !filtered
            && (self.aggregates_own_rows(select) || select.selection.is_none() && filled())
            && !returns_sets
    }

    fn aggregates_own_rows(&self, select: &Select) -> bool {
        aggregates(select, self.dialect)
            && any_call(&select.projection, |call, _| {
                is_aggregate_call(call) && !self.reads_only_outer(call, select)
            })
    }

    fn reads_only_outer(&self, call: &Expr, select: &Select) -> bool {
        let read = columns_read(call);
        if read.is_empty() {
            return false;
        }
        let inside = self
            .tables_scope(select)
            .filter(|(inside, scope)| scope.iter().all(|source| inside.reads_columns(source)));
        let Some((inside, scope)) = inside else {
            let names: Vec<_> = relations(&select.from).filter_map(relation_name).collect();
            return read.iter().all(|(relation, _)| {
                (relation.as_ref()).is_some_and(|name| !names.contains(&name.value.to_lowercase()))
            });
        };
        !read.iter().any(|(relation, column)| {
            inside.resolves_in(relation.as_ref(), column, &scope)
                || relation.is_none() && inside.resolves_in(Some(column), column, &scope)
        })
    }

    fn always_has_a_row(&self, factor: &TableFactor) -> bool {
        match factor {
            TableFactor::Derived { subquery, .. } => self.always_returns_a_row(subquery),
            TableFactor::Table {
                name, args: None, ..
            } => name.0.len() == 1 && self.virtuals.is_filled(&table_key(name, self.dialect)),
            _ => false,
        }
    }

    pub(super) fn one_row_sides(&self, from: &[TableWithJoins], scope: &Scope) -> Vec<Side> {
        let inside = LazyCell::new(|| {
            let mut inside = self.correlated(scope);
            inside.diag = Diagnostics::default();
            inside
        });
        let sides = scope.iter().zip(relations(from)).enumerate();
        sides
            .filter_map(|(at, (source, factor))| {
                let single = self.virtuals.is_single(source.table.named()?);
                let reads = match factor {
                    TableFactor::Derived {
                        lateral: true,
                        subquery,
                        ..
                    } => (single || inside.one_row_inside(subquery))
                        .then(|| inside.read_by(subquery, scope).before(at)),
                    _ => single.then(Vec::new),
                };
                Some(Side {
                    reads: reads?,
                    node: at,
                })
            })
            .collect()
    }

    fn one_row_inside(&self, query: &Query) -> bool {
        let rows = self.query_rows(query, |analyzer, select| Ok(analyzer.inside_scope(select)));
        matches!(rows, Ok(Rows::One | Rows::AtMostOne))
    }

    fn single_row(&self, query: &Query) -> bool {
        let fetched = query
            .fetch
            .as_ref()
            .filter(|fetch| !fetch.with_ties && !fetch.percent)
            .is_some_and(|fetch| fetch.quantity.as_ref().is_none_or(|n| count(n) == Some(1)));
        let limited = matches!(&query.limit_clause,
            Some(LimitClause::LimitOffset { limit: Some(limit), .. }) if count(limit) == Some(1));
        let body = match query.body.as_ref() {
            SetExpr::Select(select) => {
                select
                    .top
                    .as_ref()
                    .is_some_and(|top| top.to_string().trim() == "TOP 1")
                    || self.set_returning_items(&select.projection) == 0
                        && (select.from.is_empty() || aggregates_all(select))
            }
            SetExpr::Values(values) => values.rows.len() == 1,
            _ => false,
        };
        fetched || limited || body
    }

    fn full_scope(&self, select: &Select) -> Inferred<Option<(Self, Scope)>> {
        self.scope_of(&select.from).map(Some)
    }

    fn plain_scope(&self, select: &Select) -> Option<(Self, Scope)> {
        (self.virtuals.any_single() || compares_value(select))
            .then(|| self.tables_scope(select))
            .flatten()
    }

    fn tables_scope(&self, select: &Select) -> Option<(Self, Scope)> {
        self.scope_with(select, |factor| self.plain_table(factor))
    }

    fn inside_scope(&self, select: &Select) -> Option<(Self, Scope)> {
        self.scope_with(select, |factor| match factor {
            TableFactor::Derived { subquery, .. } => {
                self.one_row_inside(subquery).then(|| Source {
                    table: Table::OneRow,
                    ..table_source(factor, self.dialect)
                })
            }
            _ => self.plain_table(factor),
        })
    }

    fn plain_table(&self, factor: &TableFactor) -> Option<Source> {
        let plain = matches!(factor, TableFactor::Table { alias, args: None, .. }
            if alias.as_ref().is_none_or(|alias| alias.columns.is_empty()));
        plain.then(|| table_source(factor, self.dialect))
    }

    fn scope_with(
        &self,
        select: &Select,
        source: impl Fn(&TableFactor) -> Option<Source>,
    ) -> Option<(Self, Scope)> {
        let scope = relations(&select.from).map(source).collect::<Option<_>>()?;
        let mut analyzer = self.clone();
        analyzer.merged = merged_columns(&select.from, self.dialect).into();
        Some((analyzer, scope))
    }

    fn query_rows(&self, query: &Query, scoped: Scoped<'a>) -> Inferred<Rows> {
        if query.with.is_some() || !query.pipe_operators.is_empty() {
            return Ok(Rows::Unknown);
        }
        let rows = match query.body.as_ref() {
            SetExpr::Select(select) => self.select_rows(select, scoped)?,
            SetExpr::Query(inner) => self.query_rows(inner, scoped)?,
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

    fn select_rows(&self, select: &Select, scoped: Scoped<'a>) -> Inferred<Rows> {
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
        let Some((analyzer, scope)) = scoped(self, select)? else {
            return Ok(Rows::Unknown);
        };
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
            let start = at;
            at += 1;
            for join in &table.joins {
                let (constraint, outer) = match &join.join_operator {
                    JoinOperator::Join(c) | JoinOperator::Inner(c) | JoinOperator::CrossJoin(c) => {
                        (c, false)
                    }
                    JoinOperator::Left(c) | JoinOperator::LeftOuter(c) => (c, true),
                    _ => return Rows::Unknown,
                };
                let limits = if outer { at..at + 1 } else { 0..scope.len() };
                match constraint {
                    JoinConstraint::On(condition) => {
                        self.pin_on(&On { condition, limits }, scope, &mut pins);
                    }
                    JoinConstraint::Using(columns) => {
                        let using = Using {
                            columns,
                            left: start..at,
                            right: at,
                            limits,
                        };
                        if self.pin_using(&using, scope, &mut pins).is_none() {
                            return Rows::Unknown;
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
        self.pin_where(selection, scope, &mut pins);
        self.resolve(scope, &pins, group_by)
    }

    pub(super) fn one_row_sources(&self, ons: &[On], usings: &[Using], scope: &Scope) -> Vec<bool> {
        let mut pins = Pins::default();
        for on in ons {
            self.pin_on(on, scope, &mut pins);
        }
        for using in usings {
            let _ = self.pin_using(using, scope, &mut pins);
        }
        let keys: Vec<_> = scope
            .iter()
            .map(|source| self.source_keys(source).unwrap_or_default())
            .collect();
        settled(&keys, &pins).0
    }

    fn pin_where(&self, selection: Option<&Expr>, scope: &Scope, pins: &mut Pins) {
        if let Some(condition) = selection {
            let limits = 0..scope.len();
            self.pin_on(&On { condition, limits }, scope, pins);
        }
    }

    fn pin_on(&self, on: &On, scope: &Scope, pins: &mut Pins) {
        for conjunct in conjuncts(on.condition) {
            self.add_pin(conjunct, scope, &on.limits, pins);
        }
    }

    fn pin_using(&self, using: &Using, scope: &Scope, pins: &mut Pins) -> Option<()> {
        let idents = using
            .columns
            .iter()
            .filter_map(|name| name.0.last().and_then(|part| part.as_ident()));
        for ident in idents {
            let column = fold(ident, self.dialect);
            let left = using.left.clone().find(|&node| {
                scope.get(node).is_some_and(|source| {
                    let qualified = vec![Ident::new(source.reference.clone()), ident.clone()];
                    self.column_of(&Expr::CompoundIdentifier(qualified), scope)
                        .is_some()
                })
            })?;
            for (from, to) in [(left, using.right), (using.right, left)] {
                if using.limits.contains(&to) {
                    pins.follows.push((from, (to, column.clone())));
                }
            }
        }
        Some(())
    }

    fn source_keys(&self, source: &Source) -> Option<Vec<Vec<String>>> {
        let table = source.table.named();
        if source.table == Table::OneRow
            || table.is_some_and(|table| self.virtuals.is_single(table))
        {
            return Some(vec![Vec::new()]);
        }
        let mut keys = self.keys_of(table)?;
        if self.dialect == SqlDialect::Sqlite {
            keys.push(vec!["rowid".to_string()]);
        }
        Some(keys)
    }

    fn key_column(&self, expr: &Expr, scope: &Scope) -> Option<(usize, String)> {
        let (node, column) = self.column_of(expr, scope)?;
        match (self.dialect, column.as_str()) {
            (SqlDialect::Sqlite, "oid" | "_rowid_") => Some((node, "rowid".to_string())),
            _ => Some((node, column)),
        }
    }

    fn add_pin(&self, conjunct: &Expr, scope: &Scope, limits: &Range<usize>, pins: &mut Pins) {
        let Expr::BinaryOp {
            left,
            op: BinaryOperator::Eq,
            right,
        } = strip(conjunct)
        else {
            return;
        };
        let keeps = |node: usize| limits.contains(&node);
        let fixed = |value: &Expr, node: usize| {
            pins_value(value, scope, node) || self.locate_column(value, scope).is_some()
        };
        match (self.key_column(left, scope), self.key_column(right, scope)) {
            (Some(a), Some(b)) if a.0 != b.0 => {
                if keeps(b.0) {
                    pins.follows.push((a.0, b.clone()));
                }
                if keeps(a.0) {
                    pins.follows.push((b.0, a));
                }
            }
            (Some(column), None) if keeps(column.0) && fixed(right, column.0) => {
                pins.fixed.push(column);
            }
            (None, Some(column)) if keeps(column.0) && fixed(left, column.0) => {
                pins.fixed.push(column);
            }
            _ => {}
        }
    }

    fn resolve(&self, scope: &Scope, pins: &Pins, group_by: &[Expr]) -> Rows {
        let keys: Option<Vec<_>> = scope.iter().map(|s| self.source_keys(s)).collect();
        let Some(keys) = keys else {
            return Rows::Unknown;
        };
        let (one, known) = settled(&keys, pins);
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
            Some(source) => self.query_rows(source, Self::full_scope)?,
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
        self.pin_where(selection, &scope, &mut pins);
        self.resolve(&scope, &pins, &[])
    }
}

fn settled<'p>(
    keys: &[Vec<Vec<String>>],
    pins: &'p Pins,
) -> (Vec<bool>, HashSet<(usize, &'p str)>) {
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
    let mut one: Vec<bool> = (0..keys.len()).map(|node| fixes(node, &known)).collect();
    let mut queue: Vec<usize> = (0..keys.len()).filter(|&node| one[node]).collect();
    while let Some(from) = queue.pop() {
        for &(node, column) in follows.get(&from).into_iter().flatten() {
            known.insert((node, column));
            if !one[node] && fixes(node, &known) {
                one[node] = true;
                queue.push(node);
            }
        }
    }
    (one, known)
}

fn pins_value(value: &Expr, scope: &Scope, node: usize) -> bool {
    pins(value, &scope[node].reference)
}

fn groups_everything(group_by: &GroupByExpr) -> bool {
    matches!(group_by, GroupByExpr::Expressions(keys, modifiers)
        if modifiers.is_empty()
            && keys.iter().all(|key| matches!(key, Expr::Tuple(items) if items.is_empty())))
}

fn aggregates_all(select: &Select) -> bool {
    select.group_by == GroupByExpr::Expressions(Vec::new(), Vec::new())
        && select.projection.iter().any(|item| {
            matches!(item, SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. }
                if has_aggregate(expr))
        })
}

fn compares_value(select: &Select) -> bool {
    let mut conditions = Vec::new();
    join_conditions(&select.from, &mut conditions, &mut |_, _| {});
    conditions.extend(&select.selection);
    let column = |expr| {
        matches!(
            strip(expr),
            Expr::Identifier(_) | Expr::CompoundIdentifier(_)
        )
    };
    conditions.into_iter().flat_map(conjuncts).any(|conjunct| {
        matches!(conjunct, Expr::BinaryOp { left, op: BinaryOperator::Eq, right }
            if column(left) != column(right))
    })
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
