use std::collections::BTreeSet;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{Expr, JoinConstraint, JoinOperator, TableFactor, TableWithJoins};

use super::sources::{any_outer_join, join_constraint, relation_name};

const REACHED: usize = 64;

struct Side {
    on: usize,
    around: Option<usize>,
    opposite: Option<usize>,
}

#[derive(Default)]
pub(super) struct OuterOns {
    at: FxHashMap<*const (), usize>,
    sides: Vec<Side>,
    rows: FxHashMap<String, Option<usize>>,
    certain: BTreeSet<usize>,
}

fn address<T>(part: &T) -> *const () {
    std::ptr::from_ref(part).cast()
}

enum Part {
    Row(String),
    Side(usize),
}

#[derive(Default)]
struct Joined {
    parts: Vec<Part>,
    inner: Vec<usize>,
}

impl OuterOns {
    pub(super) fn of(from: &[TableWithJoins]) -> Self {
        let mut found = Self::default();
        if !any_outer_join(from) {
            return found;
        }
        for table in from {
            let joined = found.joined(table);
            found.certain.extend(joined.inner);
            found.enclose(joined.parts, None);
        }
        if found.certain.len() == found.at.len() {
            return Self::default();
        }
        found
    }

    pub(super) fn is_empty(&self) -> bool {
        self.at.is_empty()
    }

    pub(super) fn position(&self, on: &Expr) -> Option<usize> {
        self.at.get(&address(on)).copied()
    }

    pub(super) fn using(&self, right: &TableFactor) -> Option<usize> {
        self.at.get(&address(right)).copied()
    }

    fn joined(&mut self, table: &TableWithJoins) -> Joined {
        let mut left = self.relation(&table.relation);
        for join in &table.joins {
            let right = self.relation(&join.relation);
            let on = match join_constraint(join) {
                Some(JoinConstraint::On(on)) => Some(address(on)),
                Some(JoinConstraint::Using(_)) => Some(address(&join.relation)),
                _ => None,
            };
            left = self.join(left, &join.join_operator, on, right);
        }
        left
    }

    fn relation(&mut self, factor: &TableFactor) -> Joined {
        if let TableFactor::NestedJoin {
            table_with_joins: nested,
            alias: None,
        } = factor
        {
            return self.joined(nested);
        }
        Joined {
            parts: relation_name(factor).map(Part::Row).into_iter().collect(),
            inner: Vec::new(),
        }
    }

    fn join(
        &mut self,
        mut left: Joined,
        operator: &JoinOperator,
        on: Option<*const ()>,
        mut right: Joined,
    ) -> Joined {
        match operator {
            JoinOperator::Left(_) | JoinOperator::LeftOuter(_) => {
                right.inner.clear();
                self.hold(on, [&mut right]);
            }
            JoinOperator::Right(_) | JoinOperator::RightOuter(_) => {
                left.inner.clear();
                self.hold(on, [&mut left]);
            }
            JoinOperator::FullOuter(_) => {
                left.inner.clear();
                right.inner.clear();
                self.hold(on, [&mut left, &mut right]);
            }
            JoinOperator::Join(_) | JoinOperator::Inner(_) | JoinOperator::StraightJoin(_) => {
                left.parts.append(&mut right.parts);
                let at = self.hold(on, [&mut left]);
                left.inner.extend(at);
            }
            _ => {}
        }
        left.parts.append(&mut right.parts);
        left.inner.append(&mut right.inner);
        left
    }

    fn hold<const N: usize>(
        &mut self,
        on: Option<*const ()>,
        sides: [&mut Joined; N],
    ) -> Option<usize> {
        let at = self.at.len();
        self.at.insert(on?, at);
        let first = self.sides.len();
        for (index, joined) in sides.into_iter().enumerate() {
            let side = first + index;
            self.sides.push(Side {
                on: at,
                around: None,
                opposite: (N == 2).then_some(first + 1 - index),
            });
            self.enclose(std::mem::take(&mut joined.parts), Some(side));
            joined.parts.push(Part::Side(side));
        }
        Some(at)
    }

    fn enclose(&mut self, parts: Vec<Part>, around: Option<usize>) {
        for part in parts {
            match part {
                Part::Row(row) => {
                    self.rows.insert(row, around);
                }
                Part::Side(side) => {
                    let side = self.sides.get_mut(side);
                    side.into_iter().for_each(|side| side.around = around);
                }
            }
        }
    }
}

#[derive(Default)]
struct Reached {
    sides: FxHashSet<usize>,
    ons: BTreeSet<usize>,
}

pub(super) struct Reach<'g> {
    outer: &'g OuterOns,
    present: FxHashMap<usize, Vec<&'g str>>,
    everywhere: Reached,
}

impl<'g> Reach<'g> {
    pub(super) fn of(
        outer: &'g OuterOns,
        rows: impl Iterator<Item = (Option<usize>, &'g str)>,
    ) -> Self {
        let mut reach = Self {
            outer,
            present: FxHashMap::default(),
            everywhere: Reached::default(),
        };
        if outer.at.is_empty() {
            return reach;
        }
        let mut known = Vec::new();
        for (on, row) in rows {
            match on {
                Some(on) => reach.present.entry(on).or_default().push(row),
                None => known.push(row),
            }
        }
        reach.everywhere = reach
            .from(known, outer.certain.iter().copied(), usize::MAX)
            .unwrap_or_default();
        reach
    }

    pub(super) fn everywhere(&self, on: usize) -> bool {
        self.everywhere.ons.contains(&on)
    }

    pub(super) fn holds(&self, on: Option<usize>, ons: &BTreeSet<usize>) -> bool {
        on.is_none_or(|on| self.everywhere(on) || ons.contains(&on))
    }

    pub(super) fn ons(&self, rows: Vec<&'g str>, home: Option<usize>) -> Option<BTreeSet<usize>> {
        self.from(rows, home, REACHED).map(|reached| reached.ons)
    }

    fn from(
        &self,
        mut rows: Vec<&'g str>,
        ons: impl IntoIterator<Item = usize>,
        limit: usize,
    ) -> Option<Reached> {
        let mut reached = Reached::default();
        for on in ons {
            self.reach(on, &mut reached, &mut rows);
        }
        while let Some(row) = rows.pop() {
            let mut around = self.outer.rows.get(row).copied().flatten();
            while let Some((at, side)) = around.and_then(|at| Some((at, self.outer.sides.get(at)?)))
            {
                if self.outer.certain.contains(&side.on)
                    || self.everywhere.sides.contains(&at)
                    || !reached.sides.insert(at)
                {
                    break;
                }
                let seen =
                    |at: &usize| self.everywhere.sides.contains(at) || reached.sides.contains(at);
                if side.opposite.as_ref().is_none_or(seen) {
                    self.reach(side.on, &mut reached, &mut rows);
                }
                if reached.ons.len().max(reached.sides.len()) > limit {
                    return None;
                }
                around = side.around;
            }
        }
        Some(reached)
    }

    fn reach(&self, on: usize, reached: &mut Reached, rows: &mut Vec<&'g str>) {
        if !self.everywhere(on) && reached.ons.insert(on) {
            rows.extend(self.present.get(&on).into_iter().flatten());
        }
    }
}
