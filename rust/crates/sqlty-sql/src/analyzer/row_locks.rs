use std::collections::BTreeSet;
use std::ops::ControlFlow;

use sqlparser::ast::{
    Distinct, GroupByExpr, LockClause, Query, Select, SetExpr, Statement, TableFactor, Visit,
    Visitor,
};

use super::context::Analyzer;
use super::names::object_name;
use super::nullable_sides::nullable_sides;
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
        }
        for query in &queries.locked {
            let found = query
                .locks
                .iter()
                .find_map(|lock| self.lock_problem(query, lock, &queries.ctes));
            if let Some(problem) = found {
                self.reject_locks(&problem);
            }
        }
    }

    fn reject_locks(&self, problem: &str) {
        let message = format!("{} rejects row locks {problem}", self.dialect.database());
        self.diag.record(Rule::RejectedQuery, message);
    }

    fn lock_problem(
        &self,
        query: &Query,
        lock: &LockClause,
        ctes: &BTreeSet<String>,
    ) -> Option<String> {
        if let SetExpr::Values(_) = query.body.as_ref() {
            return Some("on VALUES".to_string());
        }
        let name = match &lock.of {
            Some(of) if of.0.len() > 1 => {
                return Some(format!("of `{of}`: name the table without its schema"));
            }
            of => of.as_ref().map(object_name),
        };
        let named = |factor: &TableFactor| match &name {
            Some(name) => relation_name(factor).as_deref() == Some(name.as_str()),
            None => true,
        };
        if let Some(problem) = self.unlockable(query) {
            return Some(problem.to_string());
        }
        let select = own_select(query)?;
        let target = || relations(&select.from).find(|factor| named(factor));
        if let Some(name) = &name {
            match target() {
                None if relations(&select.from).all(|factor| relation_name(factor).is_some()) => {
                    return Some(format!("of `{name}`, which is not in FROM"));
                }
                Some(factor) if is_function(factor) => {
                    return Some(format!("of `{name}`, a function"));
                }
                _ => {}
            }
        }
        let derived = relations(&select.from)
            .filter(|factor| named(factor))
            .find_map(|factor| self.derived_problem(factor));
        derived.or_else(|| {
            let sides = nullable_sides(&select.from);
            let table = sides.iter().find_map(|side| {
                let table = side
                    .tables
                    .iter()
                    .find(|table| named(table) && is_table(table, ctes))?;
                (!self.restores_rows(side, select)).then(|| relation_name(table))?
            })?;
            Some(format!(
                "of `{table}`, on the nullable side of an outer join"
            ))
        })
    }

    fn derived_problem(&self, factor: &TableFactor) -> Option<String> {
        let TableFactor::Derived { subquery, .. } = factor else {
            return None;
        };
        if let Some(problem) = self.unlockable(subquery) {
            return Some(problem.to_string());
        }
        relations(&own_select(subquery)?.from).find_map(|factor| self.derived_problem(factor))
    }

    fn unlockable(&self, query: &Query) -> Option<&'static str> {
        if let SetExpr::SetOperation { .. } = query.body.as_ref() {
            return Some(UNITED);
        }
        if let SetExpr::Query(inner) = query.body.as_ref() {
            return self.unlockable(inner);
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
            _ => {}
        }
    }
    false
}

fn own_select(query: &Query) -> Option<&Select> {
    match query.body.as_ref() {
        SetExpr::Select(select) => Some(select),
        SetExpr::Query(inner) => own_select(inner),
        _ => None,
    }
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

fn is_table(factor: &TableFactor, ctes: &BTreeSet<String>) -> bool {
    matches!(factor, TableFactor::Table { name, args: None, .. } if !ctes.contains(&object_name(name)))
}

#[derive(Default)]
struct Queries {
    locked: Vec<Query>,
    ctes: BTreeSet<String>,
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
