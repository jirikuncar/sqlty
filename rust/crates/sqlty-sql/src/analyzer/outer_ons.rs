use std::collections::BTreeSet;

use rustc_hash::FxHashMap;
use sqlparser::ast::{Expr, JoinConstraint, JoinOperator, TableFactor, TableWithJoins};

use super::sources::relation_name;

const REACHED: usize = 64;

#[derive(Default)]
pub(super) struct OuterOns {
    at: FxHashMap<*const Expr, usize>,
    joining: FxHashMap<String, Vec<usize>>,
}

impl OuterOns {
    pub(super) fn of(from: &[TableWithJoins]) -> Self {
        let mut found = Self::default();
        for table in from {
            found.joined(table);
        }
        found
    }

    pub(super) fn position(&self, on: &Expr) -> Option<usize> {
        self.at.get(&std::ptr::from_ref(on)).copied()
    }

    fn joined(&mut self, table: &TableWithJoins) -> Vec<String> {
        let mut left = self.relation(&table.relation);
        for join in &table.joins {
            let right = self.relation(&join.relation);
            match &join.join_operator {
                JoinOperator::Left(JoinConstraint::On(on))
                | JoinOperator::LeftOuter(JoinConstraint::On(on)) => self.add(on, right.iter()),
                JoinOperator::Right(JoinConstraint::On(on))
                | JoinOperator::RightOuter(JoinConstraint::On(on)) => self.add(on, left.iter()),
                JoinOperator::FullOuter(JoinConstraint::On(on)) => {
                    self.add(on, left.iter().chain(&right));
                }
                _ => {}
            }
            left.extend(right);
        }
        left
    }

    fn relation(&mut self, factor: &TableFactor) -> Vec<String> {
        if let TableFactor::NestedJoin {
            table_with_joins: nested,
            alias: None,
        } = factor
        {
            return self.joined(nested);
        }
        relation_name(factor).into_iter().collect()
    }

    fn add<'n>(&mut self, on: &Expr, rows: impl Iterator<Item = &'n String>) {
        let at = self.at.len();
        self.at.insert(std::ptr::from_ref(on), at);
        for row in rows {
            self.joining.entry(row.clone()).or_default().push(at);
        }
    }
}

pub(super) struct Reach<'g> {
    outer: &'g OuterOns,
    rows: FxHashMap<usize, Vec<&'g str>>,
    everywhere: BTreeSet<usize>,
}

impl<'g> Reach<'g> {
    pub(super) fn of(
        outer: &'g OuterOns,
        compared: impl Iterator<Item = (Option<usize>, &'g str)>,
    ) -> Self {
        let (mut rows, mut known) = (FxHashMap::<usize, Vec<&str>>::default(), Vec::new());
        if !outer.at.is_empty() {
            for (on, row) in compared {
                match on {
                    Some(on) => rows.entry(on).or_default().push(row),
                    None => known.push(row),
                }
            }
        }
        let mut reach = Self {
            outer,
            rows,
            everywhere: BTreeSet::default(),
        };
        reach.everywhere = reach.from(known, None, usize::MAX).unwrap_or_default();
        reach
    }

    pub(super) fn ons(&self, rows: Vec<&'g str>, home: Option<usize>) -> Option<BTreeSet<usize>> {
        self.from(rows, home, REACHED)
    }

    pub(super) fn holds(&self, on: Option<usize>, ons: &BTreeSet<usize>) -> bool {
        on.is_none_or(|on| self.everywhere.contains(&on) || ons.contains(&on))
    }

    fn from(
        &self,
        mut rows: Vec<&'g str>,
        home: Option<usize>,
        limit: usize,
    ) -> Option<BTreeSet<usize>> {
        let mut found = BTreeSet::default();
        let mut pending: Vec<usize> = home.into_iter().collect();
        loop {
            while let Some(on) = pending.pop() {
                if !self.everywhere.contains(&on) && found.insert(on) {
                    rows.extend(self.rows.get(&on).into_iter().flatten());
                }
            }
            if found.len() > limit {
                return None;
            }
            let Some(row) = rows.pop() else {
                return Some(found);
            };
            pending.extend(self.outer.joining.get(row).into_iter().flatten());
        }
    }
}
