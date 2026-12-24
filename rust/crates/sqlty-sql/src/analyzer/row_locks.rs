use std::ops::ControlFlow;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{
    Distinct, GroupByExpr, ObjectName, Query, Select, SetExpr, Statement, TableFactor, Visit,
    Visitor,
};

use super::context::Analyzer;
use super::names::{object_name, table_key};
use super::query::order_keys;
use super::sources::{relation_name, relations};
use crate::diagnostics::Rule;

const UNITED: &str = "with UNION, INTERSECT or EXCEPT";

impl Analyzer<'_> {
    pub(super) fn check_row_locks(&self, stmt: &Statement) {
        let mut queries = Queries::default();
        let _ = stmt.visit(&mut queries);
        if queries.united {
            self.reject_locks(UNITED);
            return;
        }
        for query in &queries.locked {
            if let Some(problem) = self.lock_problem(query, &queries.ctes) {
                self.reject_locks(&problem);
            }
        }
    }

    fn reject_locks(&self, problem: &str) {
        let message = format!("{} rejects row locks {problem}", self.dialect.database());
        self.diag.record(Rule::RejectedQuery, message);
    }

    fn lock_problem(&self, query: &Query, ctes: &FxHashSet<String>) -> Option<String> {
        if let SetExpr::Values(_) = unwrapped(query).body.as_ref() {
            return Some("on VALUES".to_string());
        }
        let names: Vec<&ObjectName> = query.locks.iter().filter_map(|l| l.of.as_ref()).collect();
        if let Some(name) = names.iter().find(|name| name.0.len() > 1) {
            return Some(format!("of `{name}`: name the table without its schema"));
        }
        let all = names.len() < query.locks.len();
        let names: Vec<String> = names.into_iter().map(object_name).collect();
        self.unlockable(query).map(str::to_string).or_else(|| {
            let select = own_select(query)?;
            let misnamed = || misnamed(&names, select);
            let named: FxHashSet<&str> = names.iter().map(String::as_str).collect();
            let locks = |factor: &TableFactor| {
                all || relation_name(factor).is_some_and(|name| named.contains(name.as_str()))
            };
            misnamed().or_else(|| self.source_problem(select, ctes, &locks))
        })
    }

    fn source_problem(
        &self,
        select: &Select,
        ctes: &FxHashSet<String>,
        locks: &dyn Fn(&TableFactor) -> bool,
    ) -> Option<String> {
        let derived = relations(&select.from)
            .filter(|factor| locks(factor))
            .find_map(|factor| {
                let TableFactor::Derived { subquery, .. } = factor else {
                    return None;
                };
                self.unlockable(subquery).map(str::to_string).or_else(|| {
                    let inner = own_select(subquery)?;
                    self.source_problem(inner, ctes, &|_| true)
                })
            });
        derived.or_else(|| {
            let table = self.locked_nullable_table(select, |factor| {
                locks(factor) && self.is_table(factor, ctes)
            })?;
            let name = relation_name(table)?;
            Some(format!(
                "of `{name}`, on the nullable side of an outer join"
            ))
        })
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
        let query = unwrapped(query);
        if let SetExpr::SetOperation { .. } = query.body.as_ref() {
            return Some(UNITED);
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
        let keys = order_keys(query);
        let called = || {
            let ordered = || keys.iter().find_map(|key| self.placed_call(*key));
            self.placed_call(&select.projection).or_else(ordered)
        };
        let returns_sets = || {
            self.set_returning_items(&select.projection) > 0
                || keys.iter().any(|key| self.calls_set_returning(key))
        };
        clauses
            .iter()
            .find_map(|(found, clause)| found.then_some(*clause))
            .or_else(called)
            .or_else(|| returns_sets().then_some("with set-returning functions in the select list"))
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
            SetExpr::Query(operand) => bodies.push(&operand.body),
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

fn misnamed(names: &[String], select: &Select) -> Option<String> {
    let mut sources: FxHashMap<Option<String>, bool> = FxHashMap::default();
    if !names.is_empty() {
        sources.extend(relations(&select.from).map(|f| (relation_name(f), is_function(f))));
    }
    let hidden = sources.contains_key(&None);
    names
        .iter()
        .find_map(|name| match sources.get(&Some(name.clone())) {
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

#[derive(Default)]
struct Queries {
    locked: Vec<Query>,
    ctes: FxHashSet<String>,
    united: bool,
}

impl Visitor for Queries {
    type Break = ();

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        let tables = query.with.iter().flat_map(|with| &with.cte_tables);
        self.ctes
            .extend(tables.map(|cte| cte.alias.name.value.to_lowercase()));
        self.united |= locks_an_operand(query);
        if !query.locks.is_empty() {
            self.locked.push(query.clone());
        }
        ControlFlow::Continue(())
    }
}
