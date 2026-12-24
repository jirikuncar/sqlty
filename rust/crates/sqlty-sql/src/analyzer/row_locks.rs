use std::ops::ControlFlow;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{
    Distinct, GroupByExpr, Query, Select, SetExpr, Statement, TableFactor, Visit, Visitor,
};

use super::context::Analyzer;
use super::names::{object_name, table_key};
use super::query::order_keys;
use super::sources::{relation_name, relations};
use crate::diagnostics::Rule;

const UNITED: &str = "with UNION, INTERSECT or EXCEPT";

type Locked = Option<FxHashSet<*const TableFactor>>;

impl Analyzer<'_> {
    pub(super) fn check_row_locks(&self, stmt: &Statement) {
        let mut queries = Queries {
            analyzer: self,
            problems: Vec::new(),
            ctes: FxHashSet::default(),
            united: false,
        };
        let _ = stmt.visit(&mut queries);
        if queries.united {
            self.reject_locks(UNITED);
            return;
        }
        if let (Statement::Query(query), true) = (stmt, queries.problems.is_empty()) {
            let joined = self.outer_joined(query, &queries.ctes);
            queries.problems.extend(joined);
        }
        for problem in &queries.problems {
            self.reject_locks(problem);
        }
    }

    fn reject_locks(&self, problem: &str) {
        let message = format!("{} rejects row locks {problem}", self.dialect.database());
        self.diag.record(Rule::RejectedQuery, message);
    }

    fn lock_problem(&self, query: &Query) -> Option<String> {
        if let SetExpr::Values(_) = unwrapped(query).body.as_ref() {
            return Some("on VALUES".to_string());
        }
        let mut names = query.locks.iter().filter_map(|lock| lock.of.as_ref());
        if let Some(name) = names.find(|name| name.0.len() > 1) {
            return Some(format!("of `{name}`: name the table without its schema"));
        }
        if let Some(problem) = self.unlockable(query) {
            return Some(problem.to_string());
        }
        let select = own_select(query)?;
        misnamed(query, select).or_else(|| {
            let locked = locked_factors(query, select);
            let mut derived = unlocked_queries(select, &locked);
            let problem = derived.find_map(|inner| self.derived_problem(inner));
            problem.map(str::to_string)
        })
    }

    fn derived_problem(&self, query: &Query) -> Option<&'static str> {
        self.unlockable(query).or_else(|| {
            unlocked_queries(own_select(query)?, &None)
                .find_map(|inner| self.derived_problem(inner))
        })
    }

    fn outer_joined(&self, query: &Query, ctes: &FxHashSet<String>) -> Option<String> {
        if query.locks.is_empty() {
            return None;
        }
        let mut select = own_select(query)?;
        let mut locked = locked_factors(query, select);
        while let Some(inner) = only_source(select) {
            select = own_select(inner)?;
            locked = None;
        }
        let table = self.locked_nullable_table(select, |factor| {
            holds(&locked, factor) && self.is_table(factor, ctes)
        })?;
        let name = relation_name(table)?;
        Some(format!(
            "of `{name}`, on the nullable side of an outer join"
        ))
    }

    fn is_table(&self, factor: &TableFactor, ctes: &FxHashSet<String>) -> bool {
        let TableFactor::Table {
            name, args: None, ..
        } = factor
        else {
            return false;
        };
        let key = table_key(name, self.dialect);
        let listed = self.schema.is_empty() || self.schema.unique_keys(&key).is_some();
        listed && !ctes.contains(&object_name(name))
    }

    fn unlockable(&self, query: &Query) -> Option<&'static str> {
        let keys = order_keys(query);
        let ordered = || keys.iter().find_map(|key| self.placed_call(*key));
        match query.body.as_ref() {
            SetExpr::Query(inner) => return ordered().or_else(|| self.unlockable(inner)),
            SetExpr::SetOperation { .. } => return Some(UNITED),
            _ => {}
        }
        let select = own_select(query)?;
        let grouped = !matches!(
            &select.group_by,
            GroupByExpr::Expressions(keys, modifiers) if keys.is_empty() && modifiers.is_empty()
        );
        let clauses = [
            (
                matches!(select.distinct, Some(Distinct::Distinct | Distinct::On(_))),
                "with DISTINCT",
            ),
            (grouped, "with GROUP BY"),
            (select.having.is_some(), "with HAVING"),
        ];
        clauses
            .iter()
            .find_map(|(found, clause)| found.then_some(*clause))
            .or_else(|| self.placed_call(&select.projection))
            .or_else(ordered)
    }
}

fn holds(locked: &Locked, factor: &TableFactor) -> bool {
    let at = std::ptr::from_ref(factor);
    locked.as_ref().is_none_or(|factors| factors.contains(&at))
}

fn locked_factors(query: &Query, select: &Select) -> Locked {
    let names: Option<FxHashSet<String>> = (query.locks.iter())
        .map(|lock| lock.of.as_ref().map(object_name))
        .collect();
    let mut names = names?;
    let mut first =
        |factor: &&TableFactor| relation_name(factor).is_some_and(|name| names.remove(&name));
    let factors = relations(&select.from).filter(|factor| first(factor));
    Some(factors.map(std::ptr::from_ref).collect())
}

fn unlocked_queries<'q>(select: &'q Select, locked: &'q Locked) -> impl Iterator<Item = &'q Query> {
    relations(&select.from)
        .filter(|factor| holds(locked, factor))
        .filter_map(derived_query)
        .filter(|inner| inner.locks.is_empty())
}

fn derived_query(factor: &TableFactor) -> Option<&Query> {
    match factor {
        TableFactor::Derived { subquery, .. } => Some(subquery),
        _ => None,
    }
}

fn only_source(select: &Select) -> Option<&Query> {
    match (select.from.as_slice(), &select.selection) {
        ([table], None) if table.joins.is_empty() => derived_query(&table.relation),
        _ => None,
    }
}

fn locks_an_operand(query: &Query) -> bool {
    let mut bodies = match query.body.as_ref() {
        SetExpr::SetOperation { left, right, .. } => vec![left, right],
        _ => return false,
    };
    while let Some(body) = bodies.pop() {
        match body.as_ref() {
            SetExpr::SetOperation { left, right, .. } => bodies.extend([left, right]),
            SetExpr::Query(operand) if !operand.locks.is_empty() => return true,
            SetExpr::Query(operand) if matches!(*operand.body, SetExpr::Query(_)) => {
                bodies.push(&operand.body);
            }
            _ => {}
        }
    }
    false
}

fn unwrapped(mut query: &Query) -> &Query {
    while let SetExpr::Query(inner) = query.body.as_ref() {
        query = inner;
    }
    query
}

fn own_select(query: &Query) -> Option<&Select> {
    match unwrapped(query).body.as_ref() {
        SetExpr::Select(select) => Some(select),
        _ => None,
    }
}

fn misnamed(query: &Query, select: &Select) -> Option<String> {
    let mut names = query.locks.iter().filter_map(|lock| lock.of.as_ref());
    let mut sources: FxHashMap<Option<String>, bool> = FxHashMap::default();
    for factor in relations(&select.from) {
        let name = relation_name(factor);
        sources.entry(name).or_insert_with(|| is_function(factor));
    }
    let hidden = sources.contains_key(&None);
    names.find_map(|name| match sources.get(&Some(object_name(name))) {
        Some(true) => Some(format!("of `{name}`, a function")),
        None if !hidden => Some(format!("of `{name}`, which is not in FROM")),
        _ => None,
    })
}

fn is_function(factor: &TableFactor) -> bool {
    matches!(
        factor,
        TableFactor::Function { .. }
            | TableFactor::TableFunction { .. }
            | TableFactor::UNNEST { .. }
            | TableFactor::Table { args: Some(_), .. }
    )
}

struct Queries<'a, 's> {
    analyzer: &'a Analyzer<'s>,
    problems: Vec<String>,
    ctes: FxHashSet<String>,
    united: bool,
}

impl Visitor for Queries<'_, '_> {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        let tables = query.with.iter().flat_map(|with| &with.cte_tables);
        self.ctes
            .extend(tables.map(|cte| cte.alias.name.value.to_lowercase()));
        self.united |= locks_an_operand(query);
        if !query.locks.is_empty() {
            self.problems.extend(self.analyzer.lock_problem(query));
        }
        ControlFlow::Continue(())
    }
}
