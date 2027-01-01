use std::cell::{LazyCell, OnceCell};
use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;
use std::slice;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{visit_expressions, Function, InTarget, Spanned};
use sqlparser::ast::{
    Distinct, DuplicateTreatment, Expr, FunctionArguments, GroupByExpr, Ident, JoinConstraint,
    JoinOperator, ObjectNamePart, Query, Select, SelectItem, SetExpr, TableFactor, TableWithJoins,
    Value, Visit, Visitor,
};
use sqlparser::tokenizer::Span;

use super::ast::{as_written, conjuncts, equalities, is_star, strip};
use super::cardinality::{Side, Tie};
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::functions::{function_name, is_aggregate_call};
use super::grouping::has_aggregate;
use super::names::table_key;
use super::reads::whole_rows;
use super::sources::{join_constraint, Scope};
use crate::catalog::fold;
use crate::column::Column;
use crate::diagnostics::Rule;
use crate::migrations::volatility::{unstable_call, Volatility};

const DUPLICATE_SENSITIVE: [&str; 10] = [
    "SUM",
    "AVG",
    "COUNT",
    "STRING_AGG",
    "ARRAY_AGG",
    "GROUP_CONCAT",
    "JSON_AGG",
    "JSONB_AGG",
    "JSON_GROUP_ARRAY",
    "LISTAGG",
];

const VOLATILE_OUTSIDE_POSTGRES: [&str; 5] =
    ["RAND", "RANDOMBLOB", "RANDOM_BYTES", "UUID", "UUID_SHORT"];

impl Analyzer<'_> {
    pub(super) fn check_fanout(&self, select: &Select, scope: &Scope) {
        if !self.diag.enabled() || !self.judges_names() || scope.len() < 2 {
            return;
        }
        let mut aggregates = Vec::new();
        for item in &select.projection {
            if let SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } = item {
                collect_aggregates(expr, self.dialect, &mut aggregates);
            }
        }
        if let Some(having) = &select.having {
            collect_aggregates(having, self.dialect, &mut aggregates);
        }
        aggregates.retain(|aggregate| aggregate.sensitive);
        if aggregates.is_empty() {
            return;
        }
        let tables: Vec<Option<&str>> = scope
            .iter()
            .map(|source| {
                let table = source.table.named()?;
                (!self.virtuals.contains_key(table))
                    .then(|| table.rsplit('.').next().unwrap_or(table))
            })
            .collect();
        let sides = self.one_row_sides(&select.from, scope);
        let mut graph = Graph {
            keys: self.keys_beside(scope, &sides),
            names: scope
                .iter()
                .zip(&tables)
                .map(|(source, table)| match table {
                    Some(table) if tables.iter().filter(|t| *t == &Some(*table)).count() == 1 => {
                        table.to_string()
                    }
                    _ => source.reference.clone(),
                })
                .collect(),
            pairs: Vec::new(),
            fixed: Vec::new(),
            computed: Vec::new(),
            sides,
        };
        let mut conditions = Vec::new();
        join_conditions(&select.from, &mut conditions, &mut |using, right| {
            self.using_pairs(using, right, scope, &mut graph);
        });
        conditions.extend(&select.selection);
        for condition in conditions {
            for equality in conjuncts(condition).into_iter().flat_map(equalities) {
                self.add_equality(equality, scope, &mut graph);
            }
        }
        let joins = Joins::new(&graph, &graph.keys, &[], &[]);
        let ties =
            LazyCell::new(|| self.ties(&select.from, scope, &graph.keys, &|a, b| joins.one(a, b)));
        let tied_keys = LazyCell::new(|| {
            let mut keys = graph.keys.clone();
            for Tie { side, key, .. } in ties.iter() {
                if let (Some(own), Some(key)) = (keys.get_mut(*side), key) {
                    *own = Some(vec![key.clone()]);
                }
            }
            keys
        });
        let optional = LazyCell::new(|| {
            let mut optional = vec![false; graph.keys.len()];
            for reference in self.null_extended(&select.from) {
                let node = scope.position(&reference);
                let node = node.and_then(|node| optional.get_mut(node));
                node.into_iter().for_each(|node| *node = true);
            }
            optional
        });
        let tied = LazyCell::new(|| Joins::new(&graph, &tied_keys, &ties, &optional));
        let tied = || (!ties.is_empty()).then(|| &*tied);
        let grouped: Vec<(usize, String)> = match &select.group_by {
            GroupByExpr::Expressions(keys, _) => keys
                .iter()
                .filter_map(|key| self.column_of(key, scope))
                .collect(),
            GroupByExpr::All(_) => Vec::new(),
        };
        let grouped = LazyCell::new(|| graph.grouped(&grouped));
        for aggregate in &aggregates {
            let mut nodes: Vec<usize> = Vec::new();
            for column in &aggregate.columns {
                if let Some((node, _)) = self.column_of(column, scope) {
                    if !nodes.contains(&node) {
                        nodes.push(node);
                    }
                }
            }
            let repeated: Option<Vec<(usize, usize)>> = nodes
                .iter()
                .map(|&node| Some((node, joins.multiplier(node, &tied)?)))
                .collect();
            let Some(&(node, by)) = repeated.as_ref().and_then(|found| found.first()) else {
                continue;
            };
            if aggregate.idempotent && nodes.iter().all(|&node| grouped.get(node) == Some(&true)) {
                continue;
            }
            let _at = self.diag.at(aggregate.span);
            self.diag.record(
                Rule::FanoutAggregate,
                format!(
                    "{} aggregates {}, whose rows repeat once per {} row",
                    aggregate.text, graph.names[node], graph.names[by]
                ),
            );
        }
        if let Some((from, a, b)) = joins.chasm(&tied) {
            self.diag.record(
                Rule::ChasmJoin,
                format!(
                    "{} joins {} and {} one-to-many, so each row of one repeats once per row of the other",
                    graph.names[from], graph.names[a], graph.names[b]
                ),
            );
        }
        for (a, b) in joins.unproven() {
            self.diag.record(
                Rule::UnprovenJoin,
                format!(
                    "the join of {} and {} matches no primary or unique key, so how often it repeats their rows is unknown",
                    graph.names[a], graph.names[b]
                ),
            );
        }
    }

    fn keys_beside(&self, scope: &Scope, sides: &[Side]) -> Vec<Option<Vec<Vec<String>>>> {
        let mut keys: Vec<_> = (scope.iter())
            .map(|source| self.keys_of(source.table.named()))
            .collect();
        for side in sides.iter().filter(|side| !side.reads.is_empty()) {
            let own = keys.get_mut(side.node).into_iter();
            own.for_each(|own| *own = own.take().filter(|own| !own.iter().any(Vec::is_empty)));
        }
        keys
    }

    pub(super) fn keys_of(&self, table: Option<&str>) -> Option<Vec<Vec<String>>> {
        let table = table?;
        if self.virtual_columns(table).is_some() {
            return self.virtuals.key(table).map(|key| vec![key.to_vec()]);
        }
        let keys = self.schema.unique_keys(table)?;
        Some(
            keys.into_iter()
                .map(|key| key.into_iter().map(str::to_string).collect())
                .collect(),
        )
    }

    pub(super) fn column_of(&self, expr: &Expr, scope: &Scope) -> Option<(usize, String)> {
        let expr = strip(expr);
        if !matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
            return None;
        }
        let (reference, _, column) = self.locate_column(expr, scope)?;
        let node = scope.position(&reference)?;
        Some((node, column))
    }

    fn add_equality(&self, (left, right): (&Expr, &Expr), scope: &Scope, graph: &mut Graph) {
        match (self.column_of(left, scope), self.column_of(right, scope)) {
            (Some(a), Some(b)) if a.0 != b.0 => graph.pairs.push((a, b)),
            (Some(column), None) => self.add_value(column, right, scope, graph),
            (None, Some(column)) => self.add_value(column, left, scope, graph),
            _ => {}
        }
    }

    fn add_value(&self, column: (usize, String), value: &Expr, scope: &Scope, graph: &mut Graph) {
        let source = scope.get(column.0);
        if source.is_some_and(|source| pins(value, &source.reference)) {
            graph.fixed.push(column);
        } else if let Some(sources) = self.sources_of(value, column.0, scope) {
            graph.computed.push((sources, column));
        }
    }

    fn sources_of(&self, value: &Expr, target: usize, scope: &Scope) -> Option<Vec<usize>> {
        let volatile = matches!(
            unstable_call(value, &FxHashMap::default()),
            Some((Volatility::Volatile, _))
        );
        let (mut outside, mut read) = (Vec::new(), Vec::new());
        columns_in(value, &mut outside);
        let opaque = visit_expressions(value, |expr| match expr {
            Expr::Function(func) if is_opaque(func) => ControlFlow::Break(()),
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => {
                read.push(expr.clone());
                ControlFlow::Continue(())
            }
            _ => ControlFlow::Continue(()),
        });
        if volatile || opaque.is_break() || unqualified(&read) > unqualified(&outside) {
            return None;
        }
        let mut sources = Vec::new();
        for column in &read {
            let position = self
                .locate_column(column, scope)
                .map(|(reference, ..)| scope.position(&reference));
            match (position, column) {
                (Some(Some(node)), _) if node != target => sources.push(node),
                (Some(None), _) => {}
                (None, Expr::CompoundIdentifier(parts)) if !names_source(parts, scope) => {}
                _ => return None,
            }
        }
        Some(sources)
    }

    fn using_pairs(&self, using: &[Ident], right: &TableFactor, scope: &Scope, graph: &mut Graph) {
        let Some(right) =
            super::sources::relation_name(right).and_then(|name| scope.position(&name))
        else {
            return;
        };
        for ident in using {
            let column = fold(ident, self.dialect);
            let left = scope[..right].iter().position(|source| {
                let qualified = Expr::CompoundIdentifier(vec![
                    Ident::new(source.reference.clone()),
                    ident.clone(),
                ]);
                self.locate_column(&qualified, scope).is_some()
            });
            if let Some(left) = left {
                graph.pairs.push(((left, column.clone()), (right, column)));
            }
        }
    }

    pub(super) fn output_key(&self, query: &Query, columns: &[Column]) -> Option<Vec<String>> {
        if !self.diag.enabled() {
            return None;
        }
        let SetExpr::Select(select) = query.body.as_ref() else {
            return None;
        };
        let ctes: Vec<String> = query
            .with
            .iter()
            .flat_map(|with| &with.cte_tables)
            .map(|cte| fold(&cte.alias.name, self.dialect))
            .collect();
        let positions = self.key_positions(select, &ctes)?;
        positions
            .into_iter()
            .map(|at| columns.get(at).map(|column| column.name.clone()))
            .collect()
    }

    fn key_positions(&self, select: &Select, ctes: &[String]) -> Option<Vec<usize>> {
        let items = &select.projection;
        let starred = items.iter().any(is_star);
        let grouping = match &select.group_by {
            GroupByExpr::Expressions(keys, _) => keys.as_slice(),
            GroupByExpr::All(_) => return None,
        };
        let positions = |keys: &[Expr]| -> Option<Vec<usize>> {
            keys.iter().map(|key| position_of(key, items)).collect()
        };
        match &select.distinct {
            Some(Distinct::Distinct) if !starred => return Some((0..items.len()).collect()),
            Some(Distinct::On(keys)) if !starred => return positions(keys),
            _ => {}
        }
        if starred {
            return None;
        }
        if !grouping.is_empty() {
            if grouping.iter().any(|key| {
                matches!(
                    key,
                    Expr::Rollup(_) | Expr::Cube(_) | Expr::GroupingSets(_) | Expr::Tuple(_)
                )
            }) {
                return None;
            }
            return positions(grouping);
        }
        let aggregating = items.iter().any(|item| {
            matches!(item, SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. }
                if has_aggregate(expr, self.dialect))
        });
        if aggregating {
            return Some(Vec::new());
        }
        let [from] = select.from.as_slice() else {
            return None;
        };
        let TableFactor::Table {
            name, args: None, ..
        } = &from.relation
        else {
            return None;
        };
        let cte = |part: &ObjectNamePart| {
            part.as_ident()
                .is_some_and(|ident| ctes.contains(&fold(ident, self.dialect)))
        };
        let shadowed = matches!(name.0.as_slice(), [part] if cte(part));
        if !from.joins.is_empty() || shadowed || self.is_virtual(name) {
            return None;
        }
        let keys = self.schema.unique_keys(&table_key(name, self.dialect))?;
        keys.into_iter().find_map(|key| {
            key.into_iter()
                .map(|column| {
                    items.iter().position(|item| match item {
                        SelectItem::UnnamedExpr(Expr::Identifier(ident)) => {
                            fold(ident, self.dialect) == column
                        }
                        SelectItem::UnnamedExpr(Expr::CompoundIdentifier(parts)) => parts
                            .last()
                            .is_some_and(|ident| fold(ident, self.dialect) == column),
                        _ => false,
                    })
                })
                .collect()
        })
    }
}

fn position_of(key: &Expr, items: &[SelectItem]) -> Option<usize> {
    if let Expr::Value(value) = key {
        if let Value::Number(n, _) = &value.value {
            return n
                .parse::<usize>()
                .ok()?
                .checked_sub(1)
                .filter(|&at| at < items.len());
        }
    }
    let key_name = match key {
        Expr::Identifier(ident) => Some(ident.value.to_lowercase()),
        _ => None,
    };
    items.iter().position(|item| match item {
        SelectItem::ExprWithAlias { alias, expr } => {
            key_name.as_deref() == Some(alias.value.to_lowercase().as_str()) || expr == key
        }
        item => matches!(item, SelectItem::UnnamedExpr(expr) if expr == key
            || matches!((expr, &key_name), (Expr::CompoundIdentifier(parts), Some(name))
                if parts.last().is_some_and(|last| last.value.to_lowercase() == *name))),
    })
}

fn is_opaque(func: &Function) -> bool {
    whole_rows(func).next().is_some()
        || VOLATILE_OUTSIDE_POSTGRES.contains(&function_name(func).as_str())
}

fn unqualified(columns: &[Expr]) -> usize {
    let bare = |column: &&Expr| matches!(column, Expr::Identifier(_));
    columns.iter().filter(bare).count()
}

fn names_source(parts: &[Ident], scope: &Scope) -> bool {
    let mut parts = parts.iter().rev().skip(1);
    parts
        .next()
        .is_some_and(|qualifier| scope.position(&qualifier.value.to_lowercase()).is_some())
}

struct Graph {
    keys: Vec<Option<Vec<Vec<String>>>>,
    names: Vec<String>,
    pairs: Vec<((usize, String), (usize, String))>,
    fixed: Vec<(usize, String)>,
    computed: Vec<(Vec<usize>, (usize, String))>,
    sides: Vec<Side>,
}

impl Graph {
    fn grouped(&self, grouped: &[(usize, String)]) -> Vec<bool> {
        let mut found: Vec<bool> = (0..self.keys.len())
            .map(|node| self.key_grouped(node, grouped))
            .collect();
        for side in &self.sides {
            let read = (side.reads.iter()).all(|&node| found.get(node) == Some(&true));
            (found.get_mut(side.node).into_iter()).for_each(|found| *found |= read);
        }
        found
    }

    fn key_grouped(&self, a: usize, grouped: &[(usize, String)]) -> bool {
        self.keys[a].as_ref().is_some_and(|keys| {
            keys.iter().any(|key| {
                key.iter().all(|column| {
                    let column = (a, column.clone());
                    grouped.contains(&column)
                        || self.pairs.iter().any(|(x, y)| {
                            (*x == column && grouped.contains(y))
                                || (*y == column && grouped.contains(x))
                        })
                })
            })
        })
    }
}

struct Match<'a> {
    sources: &'a [usize],
    node: usize,
    column: Option<&'a str>,
}

struct Joins<'a> {
    keys: &'a [Option<Vec<Vec<String>>>],
    optional: &'a [bool],
    matches: Vec<Match<'a>>,
    readers: Vec<Vec<usize>>,
    direct: Vec<(usize, &'a str, Option<usize>)>,
    neighbors: Vec<Vec<usize>>,
    constant: Vec<usize>,
    reachable: Vec<usize>,
    reached: Vec<OnceCell<Closure>>,
    closures: Vec<OnceCell<Closure>>,
    fans: Vec<OnceCell<Vec<usize>>>,
    lists: BTreeMap<usize, Vec<usize>>,
    limits: BTreeMap<usize, Vec<&'a [usize]>>,
}

impl<'a> Joins<'a> {
    fn new(
        graph: &'a Graph,
        keys: &'a [Option<Vec<Vec<String>>>],
        ties: &'a [Tie],
        optional: &'a [bool],
    ) -> Self {
        let mut joins = Joins {
            keys,
            optional,
            matches: Vec::new(),
            readers: vec![Vec::new(); graph.keys.len()],
            direct: Vec::new(),
            neighbors: vec![Vec::new(); graph.keys.len()],
            constant: Vec::new(),
            reachable: Vec::new(),
            reached: vec![OnceCell::new(); graph.keys.len()],
            closures: vec![OnceCell::new(); graph.keys.len()],
            fans: vec![OnceCell::new(); graph.keys.len()],
            lists: BTreeMap::new(),
            limits: BTreeMap::new(),
        };
        for column in &graph.fixed {
            joins.add_direct(&[], column);
        }
        for (x, y) in &graph.pairs {
            joins.add_direct(slice::from_ref(&x.0), y);
            joins.add_direct(slice::from_ref(&y.0), x);
        }
        for Side { reads, node } in &graph.sides {
            (joins.neighbors.get_mut(*node).into_iter()).for_each(|near| near.extend(reads));
            joins.add(reads, *node, None);
        }
        let single: BTreeSet<usize> = graph.sides.iter().map(|side| side.node).collect();
        for Tie {
            side,
            tables,
            is_list,
            ..
        } in ties
        {
            for &table in tables {
                joins.add(slice::from_ref(side), table, None);
                let list = (*is_list && !single.contains(side)).then_some(*side);
                joins.lists.entry(table).or_default().extend(list);
            }
            joins.limits.insert(*side, Vec::new());
        }
        for near in &mut joins.neighbors {
            near.sort_unstable();
            near.dedup();
        }
        for (sources, column) in &graph.computed {
            joins.add(sources, column.0, Some(&column.1));
        }
        for found in &joins.matches {
            let limits = found.column.and_then(|_| joins.limits.get_mut(&found.node));
            limits
                .into_iter()
                .for_each(|limits| limits.push(found.sources));
        }
        for Side { reads, .. } in graph.sides.iter().filter(|side| side.reads.len() > 1) {
            for read in reads {
                let limits = joins.limits.get_mut(read);
                limits.into_iter().for_each(|limits| limits.push(reads));
            }
        }
        joins.direct.sort_unstable();
        let mut bound: Vec<(usize, Option<&str>)> = (joins.matches.iter())
            .map(|found| (found.node, found.column))
            .collect();
        bound.sort_unstable();
        joins.constant = joins.nodes_matched(|node, column| joins.is_direct(node, column, None));
        let is_bound = |node, column| bound.binary_search(&(node, column)).is_ok();
        joins.reachable = (0..joins.keys.len())
            .filter(|&node| {
                is_bound(node, None) || joins.matched(node, |column| is_bound(node, Some(column)))
            })
            .collect();
        joins
    }

    fn add(&mut self, sources: &'a [usize], node: usize, column: Option<&'a str>) {
        let at = self.matches.len();
        for &source in sources {
            (self.readers.get_mut(source).into_iter()).for_each(|readers| readers.push(at));
        }
        self.matches.push(Match {
            sources,
            node,
            column,
        });
    }

    fn add_direct(&mut self, sources: &'a [usize], column: &'a (usize, String)) {
        let source = sources.first().copied();
        self.direct.push((column.0, &column.1, source));
        if let Some(near) = source.and_then(|source| self.neighbors.get_mut(source)) {
            near.push(column.0);
        }
        self.add(sources, column.0, Some(&column.1));
    }

    fn nodes_matched(&self, column: impl Fn(usize, &'a str) -> bool) -> Vec<usize> {
        (0..self.keys.len())
            .filter(|&node| self.matched(node, |name| column(node, name)))
            .collect()
    }

    fn is_direct(&self, node: usize, column: &'a str, source: Option<usize>) -> bool {
        self.direct.binary_search(&(node, column, source)).is_ok()
    }

    fn matched(&self, node: usize, column: impl Fn(&'a str) -> bool) -> bool {
        let keys = self.keys.get(node).and_then(Option::as_ref);
        keys.is_some_and(|keys| keys.iter().any(|key| key.iter().all(|name| column(name))))
    }

    fn to_one(&self, from: usize) -> Closure {
        let mut known = FxHashSet::default();
        let mut met: FxHashMap<usize, usize> = FxHashMap::default();
        let mut present = FxHashSet::from_iter([from]);
        let mut ready: Vec<&Match> = (self.matches.iter())
            .filter(|found| found.sources.is_empty())
            .collect();
        let mut reached = Closure::default();
        reached.extend(self.constant.iter().copied());
        let mut queue = self.constant.clone();
        queue.extend(reached.insert(from).then_some(from));
        loop {
            while let Some(found) = ready.pop() {
                known.extend(found.column.map(|column| (found.node, column)));
                let whole = found.column.is_none()
                    || self.matched(found.node, |column| known.contains(&(found.node, column)));
                if whole && reached.insert(found.node) {
                    queue.push(found.node);
                }
            }
            let Some(node) = queue.pop() else {
                return reached;
            };
            let readers = self.readers.get(node).into_iter().flatten();
            let is_present = present.contains(&node) || self.optional.get(node) != Some(&true);
            let readers = readers
                .filter_map(|&at| Some((at, self.matches.get(at)?)))
                .filter(|(_, found)| is_present || found.node > node);
            for (at, found) in readers {
                present.extend((found.node < node).then_some(found.node));
                let count = match found.sources {
                    [_] => 1,
                    _ => *met.entry(at).and_modify(|count| *count += 1).or_insert(1),
                };
                ready.extend((count == found.sources.len()).then_some(found));
            }
        }
    }

    fn reached(&self, from: usize) -> Option<&Closure> {
        Some(self.reached.get(from)?.get_or_init(|| self.to_one(from)))
    }

    fn one(&self, a: usize, b: usize) -> bool {
        self.reachable.binary_search(&b).is_ok()
            && (self.proven(a, b)
                || self
                    .reached(a)
                    .is_some_and(|reached| reached.nodes.contains(&b)))
    }

    fn proven(&self, a: usize, b: usize) -> bool {
        self.matched(b, |column| {
            self.is_direct(b, column, None) || self.is_direct(b, column, Some(a))
        })
    }

    fn many(&self, a: usize, b: usize) -> bool {
        self.proven(b, a) && self.keys.get(b).is_some_and(Option::is_some) && !self.one(a, b)
    }

    fn neighbors(&self, node: usize) -> impl Iterator<Item = usize> + '_ {
        self.neighbors.get(node).into_iter().flatten().copied()
    }

    fn repeating(&self, a: usize) -> Vec<usize> {
        let candidates: Vec<usize> = match self.constant.binary_search(&a).is_ok() {
            true => (0..self.keys.len()).collect(),
            false => self.neighbors(a).collect(),
        };
        (candidates.into_iter())
            .filter(|&b| self.proven(b, a))
            .collect()
    }

    fn fans(&self, a: usize) -> &[usize] {
        let fans = self.fans.get(a);
        fans.map_or(&[], |fans| fans.get_or_init(|| self.repeating(a)))
    }

    fn unproven(&self) -> Vec<(usize, usize)> {
        (0..self.keys.len())
            .flat_map(|a| {
                self.neighbors(a)
                    .filter(move |&b| a < b)
                    .map(move |b| (a, b))
            })
            .filter(|&(a, b)| !self.proven(a, b) && !self.proven(b, a))
            .filter(|&(a, b)| !self.one(a, b) && !self.one(b, a))
            .collect()
    }

    fn closure(&self, a: usize) -> Option<&Closure> {
        Some(self.closures.get(a)?.get_or_init(|| self.close(a)))
    }

    fn close(&self, a: usize) -> Closure {
        let near = self.neighbors(a).chain(self.constant.iter().copied());
        let mut near: Vec<usize> = near.filter(|&y| !self.many(a, y)).collect();
        near.sort_unstable();
        let mut closure = Closure::default();
        closure.extend([a]);
        closure.extend(near);
        let mut spread: FxHashSet<usize> = FxHashSet::default();
        let mut at = 1;
        loop {
            while let Some(&x) = closure.order.get(at) {
                at += 1;
                let near: Vec<usize> = (self.neighbors(x))
                    .filter(|y| !closure.nodes.contains(y) && !self.many(x, *y))
                    .collect();
                closure.extend(near);
            }
            let complete = (self.reachable.iter()).all(|node| closure.nodes.contains(node));
            let next = (closure.order.iter()).find(|x| !complete && !spread.contains(*x));
            let Some((from, reached)) = next.and_then(|&x| Some((x, self.reached(x)?))) else {
                return closure;
            };
            let more: Vec<usize> = (self.reachable.iter().copied())
                .filter(|node| reached.nodes.contains(node))
                .collect();
            spread.extend(more.iter().copied().chain([from]));
            closure.extend(more);
        }
    }

    fn repeats(&self, a: usize, b: usize) -> bool {
        let Some(reached) = self.reached(a).filter(|_| !self.one(a, b)) else {
            return false;
        };
        let is_bound = |node: &usize| *node == b || reached.nodes.contains(node);
        let mut limits = self.limits.get(&b).into_iter().flatten();
        !limits.any(|limit| limit.iter().all(is_bound))
    }

    fn lists(&self, a: usize) -> impl Iterator<Item = usize> + '_ {
        self.lists.get(&a).into_iter().flatten().copied()
    }

    fn multiplier<'t>(&self, a: usize, tied: &impl Fn() -> Option<&'t Joins<'t>>) -> Option<usize> {
        let closure = self.closure(a)?;
        let fans = |x: &usize| {
            let (x, fans) = (*x, self.fans(*x).iter().copied());
            fans.filter(move |y| !closure.nodes.contains(y) && self.many(x, *y))
        };
        let Some(tied) = tied() else {
            return closure.order.iter().flat_map(fans).next();
        };
        let is_one = |node: &usize| tied.one(a, *node);
        let unexplained = |order: &[usize]| order.iter().flat_map(fans).find(|y| !is_one(y));
        let beyond = || {
            let explained = closure.order.iter().flat_map(fans);
            let near = explained.flat_map(|y| self.neighbors(y).map(move |near| (y, near)));
            near.filter(|(y, near)| !is_one(near) && !self.many(*y, *near))
                .find_map(|(_, near)| unexplained(&self.closure(near)?.order))
        };
        let reached = &tied.reached(a)?.order;
        let mut lists = reached.iter().flat_map(|&x| tied.lists(x));
        unexplained(&closure.order)
            .or_else(|| unexplained(reached))
            .or_else(beyond)
            .or_else(|| lists.find(|&list| list != a && tied.repeats(a, list)))
    }

    fn apart(&self, a: usize, b: usize) -> bool {
        self.closure(a)
            .is_some_and(|closure| !closure.nodes.contains(&b))
    }

    fn chasm<'t>(
        &self,
        tied: &impl Fn() -> Option<&'t Joins<'t>>,
    ) -> Option<(usize, usize, usize)> {
        let one = |a, b| tied().is_some_and(|tied| tied.one(a, b));
        let repeats = |a, b| tied().is_some_and(|tied| tied.repeats(a, b));
        (0..self.keys.len()).find_map(|x| {
            let lists = tied().into_iter().flat_map(|tied| tied.lists(x));
            let mut fans: BTreeMap<usize, bool> = lists.map(|list| (list, true)).collect();
            fans.extend(self.fans(x).iter().map(|&fan| (fan, false)));
            if fans.len() < 2 {
                return None;
            }
            fans.retain(|&fan, is_list| match is_list {
                true => repeats(x, fan),
                false => self.many(x, fan),
            });
            fans.iter().enumerate().find_map(|(i, (&a, &a_list))| {
                (fans.iter().skip(i + 1))
                    .filter(|(&b, _)| self.apart(a, b) && self.apart(b, a))
                    .find(|(&b, &b_list)| match a_list || b_list {
                        true => repeats(a, b) && repeats(b, a),
                        false => !one(a, b) && !one(b, a),
                    })
                    .map(|(&b, _)| (x, a, b))
            })
        })
    }
}

#[derive(Clone, Default)]
struct Closure {
    order: Vec<usize>,
    nodes: FxHashSet<usize>,
}

impl Closure {
    fn extend(&mut self, nodes: impl IntoIterator<Item = usize>) {
        for node in nodes {
            self.insert(node);
        }
    }

    fn insert(&mut self, node: usize) -> bool {
        let is_new = self.nodes.insert(node);
        self.order.extend(is_new.then_some(node));
        is_new
    }
}

struct Aggregate {
    text: String,
    span: Span,
    sensitive: bool,
    idempotent: bool,
    columns: Vec<Expr>,
}

fn collect_aggregates(expr: &Expr, dialect: SqlDialect, into: &mut Vec<Aggregate>) {
    struct Find<'a> {
        into: &'a mut Vec<Aggregate>,
        dialect: SqlDialect,
        queries: usize,
        inside: usize,
    }
    impl Visitor for Find<'_> {
        type Break = ();
        fn pre_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
            self.queries += 1;
            ControlFlow::Continue(())
        }
        fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
            self.queries -= 1;
            ControlFlow::Continue(())
        }
        fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
            if self.queries > 0 || self.inside > 0 {
                return ControlFlow::Continue(());
            }
            if let (true, Expr::Function(func)) = (is_aggregate_call(expr, self.dialect), expr) {
                self.inside += 1;
                let distinct = matches!(&func.args, FunctionArguments::List(list)
                    if list.duplicate_treatment == Some(DuplicateTreatment::Distinct));
                let mut columns = Vec::new();
                columns_in(&func.args, &mut columns);
                let name = function_name(func);
                self.into.push(Aggregate {
                    text: as_written(expr),
                    span: expr.span(),
                    sensitive: !distinct && DUPLICATE_SENSITIVE.contains(&name.as_str()),
                    idempotent: name == "AVG",
                    columns,
                });
            }
            ControlFlow::Continue(())
        }
        fn post_visit_expr(&mut self, call: &Expr) -> ControlFlow<()> {
            let leaves = self.queries == 0 && is_aggregate_call(call, self.dialect);
            self.inside = self.inside.saturating_sub(usize::from(leaves));
            ControlFlow::Continue(())
        }
    }
    let _ = expr.visit(&mut Find {
        into,
        dialect,
        queries: 0,
        inside: 0,
    });
}

pub(super) fn columns_in<V: Visit>(node: &V, into: &mut Vec<Expr>) {
    struct Find<'a> {
        into: &'a mut Vec<Expr>,
        queries: usize,
    }
    impl Visitor for Find<'_> {
        type Break = ();
        fn pre_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
            self.queries += 1;
            ControlFlow::Continue(())
        }
        fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
            self.queries -= 1;
            ControlFlow::Continue(())
        }
        fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
            if self.queries == 0
                && matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_))
            {
                self.into.push(expr.clone());
            }
            ControlFlow::Continue(())
        }
    }
    let _ = node.visit(&mut Find { into, queries: 0 });
}

pub(super) fn join_conditions<'a>(
    from: &'a [TableWithJoins],
    into: &mut Vec<&'a Expr>,
    using: &mut impl FnMut(&[Ident], &TableFactor),
) {
    for table in from {
        if let TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } = &table.relation
        {
            join_conditions(slice::from_ref(table_with_joins), into, using);
        }
        for join in &table.joins {
            if let TableFactor::NestedJoin {
                table_with_joins,
                alias: None,
            } = &join.relation
            {
                join_conditions(slice::from_ref(table_with_joins), into, using);
            }
            match join_constraint(join) {
                Some(JoinConstraint::On(on)) => into.push(on),
                Some(JoinConstraint::Using(names)) => {
                    let idents: Vec<Ident> = names
                        .iter()
                        .filter_map(|name| name.0.last()?.as_ident().cloned())
                        .collect();
                    using(&idents, &join.relation);
                }
                _ => {}
            }
        }
    }
}

pub(super) fn inner_ons(from: &[TableWithJoins]) -> Vec<(usize, &Expr)> {
    fn relation<'a>(factor: &'a TableFactor, count: &mut usize, into: &mut Vec<(usize, &'a Expr)>) {
        match factor {
            TableFactor::NestedJoin {
                table_with_joins,
                alias: None,
            } => joined(table_with_joins, count, into),
            _ => *count += 1,
        }
    }
    fn joined<'a>(table: &'a TableWithJoins, count: &mut usize, into: &mut Vec<(usize, &'a Expr)>) {
        relation(&table.relation, count, into);
        for join in &table.joins {
            relation(&join.relation, count, into);
            if let JoinOperator::Join(JoinConstraint::On(on))
            | JoinOperator::Inner(JoinConstraint::On(on))
            | JoinOperator::StraightJoin(JoinConstraint::On(on)) = &join.join_operator
            {
                into.push((*count, on));
            }
        }
    }
    let (mut count, mut into) = (0, Vec::new());
    for table in from {
        joined(table, &mut count, &mut into);
    }
    into
}

pub(super) fn pins(expr: &Expr, reference: &str) -> bool {
    struct Find<'a> {
        reference: &'a str,
        depth: usize,
    }
    impl Visitor for Find<'_> {
        type Break = ();
        fn pre_visit_query(&mut self, _: &Query) -> ControlFlow<()> {
            self.depth += 1;
            ControlFlow::Continue(())
        }
        fn post_visit_query(&mut self, _: &Query) -> ControlFlow<()> {
            self.depth -= 1;
            ControlFlow::Continue(())
        }
        fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
            match expr {
                Expr::CompoundIdentifier(parts)
                    if self.depth > 0
                        && parts.len() > 1
                        && !parts[parts.len() - 2]
                            .value
                            .eq_ignore_ascii_case(self.reference) =>
                {
                    ControlFlow::Continue(())
                }
                Expr::Identifier(_) | Expr::CompoundIdentifier(_) => ControlFlow::Break(()),
                Expr::Function(_)
                | Expr::Exists { .. }
                | Expr::In {
                    target: InTarget::Subquery(_),
                    ..
                } if self.depth == 0 => ControlFlow::Break(()),
                _ => ControlFlow::Continue(()),
            }
        }
    }
    expr.visit(&mut Find {
        reference,
        depth: 0,
    })
    .is_continue()
}
