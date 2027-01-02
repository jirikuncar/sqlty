use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::facts::{AnyOf, Facts, Learned, Shadow};
use super::merged_star::{joined, shape, using_names, Shape, Side, MAX_JOINED};
use super::narrowing::inner_joins;
use super::resolve::{ColumnRef, Resolved};
use super::sources::{any_merging_join, join_constraint, merged_columns, Scope, Source};
use super::type_algebra::common_type;
use super::typed::Typed;
use crate::column::{all_nullable, any_nullable, Column, Nulls};

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{Expr, JoinConstraint, TableFactor, TableWithJoins};

use std::{cell::RefCell, ops::Range, rc::Rc};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Key {
    pub(super) reference: String,
    pub(super) column: String,
    proven: bool,
}

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Merged {
    pub(super) keys: Vec<Key>,
    pub(super) typed: Option<Typed>,
    cast: bool,
}

impl Merged {
    pub(super) fn of(reference: &str, column: String) -> Self {
        let key = Key {
            reference: reference.to_string(),
            column,
            proven: false,
        };
        Merged {
            keys: vec![key],
            typed: None,
            cast: false,
        }
    }

    fn cast_if(self, cast: bool) -> Self {
        Merged {
            cast: self.cast || cast,
            ..self
        }
    }
}

#[derive(Clone, PartialEq, Eq)]
struct Step {
    left: Range<usize>,
    right: Range<usize>,
    side: Side,
    kept: bool,
    using: Option<Vec<String>>,
}

#[derive(Default)]
struct Read {
    merged: Option<Rc<Merged>>,
    non_null: Vec<(String, String)>,
}

#[derive(Default)]
pub(super) struct Merges {
    pub(super) names: Vec<String>,
    steps: Vec<Step>,
    pub(super) sources: Scope,
    outer: Option<Rc<Merges>>,
    read: RefCell<FxHashMap<String, Rc<Read>>>,
}

impl PartialEq for Merges {
    fn eq(&self, other: &Self) -> bool {
        self.names == other.names
            && self.steps == other.steps
            && self.sources == other.sources
            && self.outer == other.outer
    }
}

impl Eq for Merges {}

impl Merges {
    pub(super) fn proves_shared_names(&self) -> bool {
        (self.steps.iter()).any(|step| step.kept && step.using.is_none())
    }

    pub(super) fn hidden(self: &Rc<Self>, by: &Shadow) -> Rc<Self> {
        let outer = self.outer.as_ref().map(|outer| outer.hidden(by));
        if outer == self.outer && !self.sources.iter().any(|s| by.hides(&s.reference)) {
            return Rc::clone(self);
        }
        Rc::new(Merges {
            names: self.names.clone(),
            steps: self.steps.clone(),
            sources: self.sources.hidden(by),
            outer,
            read: RefCell::default(),
        })
    }

    fn level(self: &Rc<Self>) -> Option<Rc<Self>> {
        match self.steps.is_empty() {
            true => self.outer.clone(),
            false => Some(Rc::clone(self)),
        }
    }
}

struct Walk {
    dialect: SqlDialect,
    kept: FxHashSet<*const JoinConstraint>,
    steps: Vec<Step>,
    at: usize,
}

impl Walk {
    fn joins(&mut self, table: &TableWithJoins) -> Range<usize> {
        let mut left = self.factor(&table.relation);
        for join in &table.joins {
            let right = self.factor(&join.relation);
            let end = right.end;
            if let Shape::Merge(side, using) = shape(join, self.dialect) {
                let constraint = join_constraint(join).map(std::ptr::from_ref);
                self.steps.push(Step {
                    left: left.clone(),
                    right,
                    side,
                    kept: constraint.is_some_and(|constraint| self.kept.contains(&constraint)),
                    using: using.map(|names| using_names(names, self.dialect).unwrap_or_default()),
                });
            }
            left.end = end;
        }
        left
    }

    fn factor(&mut self, factor: &TableFactor) -> Range<usize> {
        if let TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } = factor
        {
            return self.joins(table_with_joins);
        }
        self.at += 1;
        self.at - 1..self.at
    }
}

impl<'a> Analyzer<'a> {
    pub(super) fn merges(&self, from: &[TableWithJoins], scope: &Scope) -> Rc<Merges> {
        let outer = self.merged.level();
        if outer.is_none() && !any_merging_join(from) {
            return Rc::default();
        }
        let mut merges = Merges {
            names: merged_columns(from, self.dialect),
            outer,
            ..Merges::default()
        };
        if !merges.names.is_empty() && joined(from) <= MAX_JOINED {
            let mut walk = Walk {
                dialect: self.dialect,
                kept: (inner_joins(from).into_iter())
                    .map(std::ptr::from_ref)
                    .collect(),
                steps: Vec::new(),
                at: 0,
            };
            for table in from {
                walk.joins(table);
            }
            merges.steps = walk.steps;
            merges.sources = scope.clone();
        }
        Rc::new(merges)
    }

    pub(super) fn merged_from(
        &self,
        source: &Source,
        column: &str,
    ) -> Option<(&Merges, Rc<Merged>)> {
        let mut levels =
            std::iter::successors(Some(&*self.merged), |merges| merges.outer.as_deref());
        let merges = levels.find(|merges| merges.sources.contains(source))?;
        Some((merges, self.read(merges, column).merged.clone()?))
    }

    pub(super) fn using_facts(&self) -> Learned {
        let merges = &self.merged;
        let using = merges.steps.iter().filter(|step| step.kept);
        let mut names: Vec<&String> = (using.filter_map(|step| step.using.as_ref()))
            .flatten()
            .collect();
        names.sort_unstable();
        names.dedup();
        let proven = (names.into_iter()).flat_map(|name| self.read(merges, name).non_null.clone());
        let columns: Vec<_> = proven.collect();
        Learned {
            present: Rc::new(columns.iter().map(|(r, _)| r.clone()).collect()),
            ..Learned::columns(columns)
        }
    }

    pub(super) fn shares_a_name(&self, resolved: &Resolved, facts: &Facts) -> bool {
        facts.natural.iter().any(|merges| {
            let source = merges.sources.find(&resolved.reference);
            source.is_some_and(|source| {
                let column = &*resolved.column;
                let renamed = source.renames.as_ref().and_then(|names| names.of(column));
                let name = renamed.map_or_else(
                    || column.to_string(),
                    |rename| self.column_key(&rename.alias).into_owned(),
                );
                (self.read(merges, &name).non_null.iter())
                    .any(|(r, c)| *r == resolved.reference && *c == column)
            })
        })
    }

    fn read(&self, merges: &Merges, name: &str) -> Rc<Read> {
        if let Some(read) = merges.read.borrow().get(name) {
            return Rc::clone(read);
        }
        let read = Rc::new(self.merge_name(merges, name));
        (merges.read.borrow_mut()).insert(name.to_string(), Rc::clone(&read));
        read
    }

    fn merge_name(&self, merges: &Merges, name: &str) -> Read {
        let scope = &merges.sources;
        let having: Vec<(usize, bool)> = (scope.iter().enumerate())
            .filter_map(|(at, source)| match self.source_column(source, name)?.2 {
                ColumnRef::System(_) => None,
                ColumnRef::Schema(column, _) => Some((at, column.invisible)),
                ColumnRef::Virtual { .. } => Some((at, false)),
            })
            .collect();
        let mut trees: Vec<(usize, Merged)> = Vec::new();
        let mut non_null = Vec::new();
        for step in &merges.steps {
            let using = step.using.as_ref();
            if using.is_some_and(|names| !names.iter().any(|using| using == name)) {
                continue;
            }
            let operand = |range: &Range<usize>| {
                if let Some((_, merged)) = trees.iter().find(|(at, _)| range.contains(at)) {
                    return Some(merged.clone());
                }
                let mut own = (having.iter())
                    .filter(|(at, hidden)| range.contains(at) && !(*hidden && using.is_none()));
                let source = scope.get(own.next()?.0)?;
                (own.next().is_none()).then(|| Merged::of(&source.reference, name.to_string()))
            };
            let (Some(left), Some(right)) = (operand(&step.left), operand(&step.right)) else {
                continue;
            };
            if step.kept {
                let proven = [&left, &right].map(|side| self.proven_key(side, scope));
                non_null.extend(proven.into_iter().flatten());
            }
            trees.retain(|(at, _)| !step.left.contains(at) && !step.right.contains(at));
            trees.push((
                step.left.start,
                self.combined(left, right, step.side, scope),
            ));
        }
        Read {
            merged: trees.into_iter().next().map(|(_, merged)| Rc::new(merged)),
            non_null,
        }
    }

    fn proven_key(&self, side: &Merged, scope: &Scope) -> Option<(String, String)> {
        let [key] = side.keys.as_slice() else {
            return None;
        };
        let read = self.key(key, scope)?;
        Some((read.reference.into_owned(), read.column.into_owned()))
    }

    pub(super) fn combined(
        &self,
        left: Merged,
        right: Merged,
        side: Side,
        scope: &Scope,
    ) -> Merged {
        let (l, r) = (
            self.merged_typed(&left, scope),
            self.merged_typed(&right, scope),
        );
        let differs = match side {
            Side::Full => l != r,
            _ => matches!(self.dialect, SqlDialect::Postgres(_)) && l.sql() != r.sql(),
        };
        let sides = [&l, &r].map(|side| side.sql_type().cloned());
        let typed = differs.then(|| common_type(l, r, self.dialect)).flatten();
        let [cast_left, cast_right] = sides.map(|sql| {
            typed
                .as_ref()
                .is_some_and(|common| common.sql_type() != sql.as_ref())
        });
        let kept = match side {
            Side::Full => Merged {
                keys: [left.keys, right.keys].concat(),
                ..left
            },
            Side::Inner if !cast_left || cast_right => left.cast_if(cast_left),
            Side::Left => left.cast_if(cast_left),
            _ => right.cast_if(cast_right),
        };
        let mut keys = kept.keys;
        for key in &mut keys {
            key.proven |= side == Side::Inner;
        }
        Merged {
            typed: typed.or(kept.typed),
            cast: kept.cast,
            keys,
        }
    }

    fn merged_typed(&self, merged: &Merged, scope: &Scope) -> Typed {
        let of = |key| Some(self.key(key, scope)?.found.typed(self.dialect));
        (merged.typed.clone())
            .or_else(|| merged.keys.first().and_then(of))
            .unwrap_or(Typed::UNKNOWN)
    }

    pub(super) fn merged_column(&self, merged: &Merged, column: &Column, scope: &Scope) -> Column {
        let nulls = self.merged_nulls(merged, scope, &self.facts);
        match &merged.typed {
            Some(typed) => Column::from_typed(column.name.clone(), typed.clone(), nulls),
            None => {
                let mut column = column.clone();
                column.set_nulls(nulls);
                column
            }
        }
    }

    pub(super) fn own_key(&self, merged: &Merged, scope: &Scope) -> Option<AnyOf> {
        (merged.cast || merged.keys.len() > 1).then(|| {
            let mut keys: AnyOf = (merged.keys.iter())
                .filter_map(|key| self.key(key, scope))
                .map(|key| (key.reference.into_owned(), key.column.into_owned()))
                .collect();
            keys.sort_unstable();
            keys
        })
    }

    pub(super) fn merged_nulls(&self, merged: &Merged, scope: &Scope, facts: &Facts) -> Nulls {
        if !facts.is_grouped_by_sets() {
            return self.merged_row_nulls(merged, scope, facts);
        }
        match self.is_rolled_up(merged, scope, facts) {
            true => Nulls::NULLABLE,
            false => self.merged_row_nulls(merged, scope, &facts.ungrouped_rows()),
        }
    }

    pub(super) fn is_rolled_up(&self, merged: &Merged, scope: &Scope, facts: &Facts) -> bool {
        let own = self.own_key(merged, scope);
        let as_a_whole = own.is_some() && std::ptr::eq(scope, &self.merged.sources);
        let by_key = || {
            (merged.keys.iter())
                .filter_map(|key| self.key(key, scope))
                .any(|key| facts.is_rolled_up(&key.reference, &key.column))
        };
        own.is_some_and(|own| facts.rolled_up_merged.contains(&own)) || (!as_a_whole && by_key())
    }

    fn merged_row_nulls(&self, merged: &Merged, scope: &Scope, facts: &Facts) -> Nulls {
        let keys: Vec<(Resolved, bool)> = (merged.keys.iter())
            .filter_map(|key| Some((self.key(key, scope)?, key.proven)))
            .collect();
        let read = (keys.iter()).map(|(key, _)| self.resolved_nulls(key, facts));
        all_nullable(read.chain(self.full_join_nulls(&keys, facts)))
    }

    pub(super) fn coalesced_nulls(
        &self,
        args: &[&Expr],
        scope: &Scope,
        facts: &Facts,
    ) -> Option<Nulls> {
        if !facts.joins_in_full() {
            return None;
        }
        let keys: Vec<(Resolved, bool)> = (args.iter())
            .filter_map(|arg| self.resolve_reference(arg, scope))
            .filter(|key| key.merged.is_none())
            .map(|key| (key, false))
            .collect();
        self.full_join_nulls(&keys, facts)
    }

    fn full_join_nulls(&self, keys: &[(Resolved, bool)], facts: &Facts) -> Option<Nulls> {
        let named: Vec<(&str, &str)> = (keys.iter())
            .map(|(key, _)| (&*key.reference, &*key.column))
            .collect();
        if facts.one_is_non_null(&named) {
            return Some(
                all_nullable(keys.iter().map(|(key, _)| self.resolved_nulls(key, facts)))
                    .narrowed(),
            );
        }
        let present = facts.one_is_present(keys.iter().map(|(key, _)| &*key.reference).collect());
        if present.is_empty() {
            return None;
        }
        let before = facts.without_joins();
        Some(any_nullable(present.into_iter().map(|reference| {
            let own = (keys.iter()).filter(|(key, _)| key.reference == reference);
            all_nullable(own.map(|(key, proven)| {
                let nulls = self.resolved_nulls(key, &before);
                match proven {
                    true => nulls.narrowed(),
                    false => nulls,
                }
            }))
        })))
    }
}
