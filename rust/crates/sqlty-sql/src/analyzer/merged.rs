use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::facts::{Facts, Learned};
use super::merged_star::{joined, shape, using_names, Shape, Side, MAX_JOINED};
use super::narrowing::inner_joins;
use super::resolve::Resolved;
use super::sources::{join_constraint, merged_columns, Scope};
use super::type_algebra::common_type;
use super::typed::Typed;
use crate::column::{all_nullable, any_nullable, Column, Nulls};

use std::ops::Range;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{Expr, JoinConstraint, ObjectName, TableFactor, TableWithJoins};

type Key = (String, String);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Merged {
    pub(super) keys: Vec<Key>,
    pub(super) typed: Option<Typed>,
}

#[derive(Default, PartialEq, Eq)]
pub(super) struct Merges {
    pub(super) names: Vec<String>,
    columns: FxHashMap<String, Merged>,
    non_null: Vec<Key>,
}

impl Merges {
    pub(super) fn column(&self, name: &str) -> Option<&Merged> {
        self.columns.get(name)
    }

    pub(super) fn learned(&self) -> Learned {
        Learned {
            present: self.non_null.iter().map(|(r, _)| r.clone()).collect(),
            ..Learned::columns(self.non_null.clone())
        }
    }
}

struct Walk<'w> {
    scope: &'w Scope,
    kept: FxHashSet<*const JoinConstraint>,
    non_null: Vec<Key>,
    at: usize,
}

type Tree = (Range<usize>, FxHashMap<String, Merged>);

impl Merged {
    pub(super) fn of(reference: &str, column: String) -> Self {
        Merged {
            keys: vec![(reference.to_string(), column)],
            typed: None,
        }
    }
}

impl Analyzer<'_> {
    pub(super) fn merges(&self, from: &[TableWithJoins], scope: &Scope) -> Rc<Merges> {
        let names = merged_columns(from, self.dialect);
        if names.is_empty() {
            return Rc::default();
        }
        let mut merges = Merges {
            names,
            ..Merges::default()
        };
        if joined(from) <= MAX_JOINED {
            let mut walk = Walk {
                scope,
                kept: inner_joins(from)
                    .into_iter()
                    .map(std::ptr::from_ref)
                    .collect(),
                non_null: Vec::new(),
                at: 0,
            };
            for table in from {
                merges.columns.extend(self.merge_joins(table, &mut walk).1);
            }
            merges.non_null = walk.non_null;
        }
        Rc::new(merges)
    }

    fn merge_joins(&self, table: &TableWithJoins, walk: &mut Walk) -> Tree {
        let mut left = self.merge_factor(&table.relation, walk);
        for join in &table.joins {
            let right = self.merge_factor(&join.relation, walk);
            if let Shape::Merge(side, using) = shape(join, self.dialect) {
                let kept = join_constraint(join)
                    .is_some_and(|constraint| walk.kept.contains(&std::ptr::from_ref(constraint)));
                for name in self.merged_names(using, &right, walk.scope) {
                    let of = |tree| self.operand(&name, tree, walk.scope);
                    let (Some(l), Some(r)) = (of(&left), of(&right)) else {
                        continue;
                    };
                    if kept {
                        walk.non_null.extend(
                            [&l, &r]
                                .map(|side| self.proven_key(side, walk.scope))
                                .into_iter()
                                .flatten(),
                        );
                    }
                    left.1.insert(name, self.combined(l, r, side, walk.scope));
                }
            }
            let mut merged = right.1;
            merged.extend(left.1);
            left.1 = merged;
            left.0.end = right.0.end;
        }
        left
    }

    fn proven_key(&self, side: &Merged, scope: &Scope) -> Option<Key> {
        let [key] = side.keys.as_slice() else {
            return None;
        };
        let read = self.key(key, scope)?;
        Some((read.reference.into_owned(), read.column.into_owned()))
    }

    fn merge_factor(&self, factor: &TableFactor, walk: &mut Walk) -> Tree {
        if let TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } = factor
        {
            return self.merge_joins(table_with_joins, walk);
        }
        walk.at += 1;
        (walk.at - 1..walk.at, FxHashMap::default())
    }

    fn merged_names(
        &self,
        using: Option<&[ObjectName]>,
        right: &Tree,
        scope: &Scope,
    ) -> Vec<String> {
        if let Some(names) = using {
            return using_names(names, self.dialect).unwrap_or_default();
        }
        let sources = scope.get(right.0.clone()).unwrap_or_default();
        let columns = sources
            .iter()
            .filter_map(|source| self.star_columns(Some(&source.reference), scope))
            .flatten();
        columns
            .map(|column| self.column_key(&column.name))
            .collect()
    }

    fn operand(&self, name: &str, (range, merged): &Tree, scope: &Scope) -> Option<Merged> {
        if let Some(merged) = merged.get(name) {
            return Some(merged.clone());
        }
        let sources = scope.get(range.clone())?;
        let mut having = sources
            .iter()
            .filter(|source| self.source_column(source, name).is_some());
        let source = having.next()?;
        (having.next().is_none()).then(|| Merged::of(&source.reference, name.to_string()))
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
            _ => matches!(self.dialect, SqlDialect::Postgres(_)) && l.sql != r.sql,
        };
        let typed = differs.then(|| common_type(l, r, self.dialect)).flatten();
        let kept = match side {
            Side::Full => Merged {
                keys: [left.keys, right.keys].concat(),
                typed: None,
            },
            Side::Right => right,
            Side::Inner if left.keys.len() > right.keys.len() => right,
            _ => left,
        };
        Merged {
            typed: typed.or(kept.typed),
            keys: kept.keys,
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

    pub(super) fn merged_nulls(&self, merged: &Merged, scope: &Scope, facts: &Facts) -> Nulls {
        let keys: Vec<Resolved> = (merged.keys.iter())
            .filter_map(|key| self.key(key, scope))
            .collect();
        let read = keys.iter().map(|key| self.resolved_nulls(key, facts));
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
        let keys: Vec<Resolved> = (args.iter())
            .filter_map(|arg| self.resolve_reference(arg, scope))
            .filter(|key| key.merged.is_none())
            .collect();
        self.full_join_nulls(&keys, facts)
    }

    fn full_join_nulls(&self, keys: &[Resolved], facts: &Facts) -> Option<Nulls> {
        let present = facts.one_is_present(keys.iter().map(|key| &*key.reference).collect());
        if present.is_empty() {
            return None;
        }
        let before = facts.without_joins();
        Some(any_nullable(present.into_iter().map(|reference| {
            let own = keys.iter().filter(|key| key.reference == reference);
            all_nullable(own.map(|key| self.resolved_nulls(key, &before)))
        })))
    }
}
