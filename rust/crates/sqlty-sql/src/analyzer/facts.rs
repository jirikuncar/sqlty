use std::collections::hash_map::Entry;
use std::collections::{BTreeSet, HashSet};
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::TableWithJoins;

use super::hashing::ExprKey;
use super::layers::{ByColumn, Layers};
use super::merged::Merges;
use super::sources::{relation_name, relations};
use crate::column::Nulls;
use crate::values::Value;

pub(super) type Matched = (String, Vec<(String, String)>);

type Columns = FxHashMap<String, FxHashSet<String>>;

pub(super) type AnyOf = Vec<(String, String)>;

pub(super) type Values = ByColumn<Vec<Value>>;

#[derive(Default)]
pub(super) struct Joins {
    pub(super) extended: Vec<String>,
    pub(super) matched: Vec<Matched>,
    pub(super) full: Vec<[Vec<String>; 2]>,
}

type MatchedKeys = FxHashMap<String, Vec<Vec<(String, String)>>>;

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Facts {
    null_extended: Rc<FxHashMap<String, usize>>,
    non_null: Layers<()>,
    present: Rc<FxHashSet<String>>,
    matched: Rc<MatchedKeys>,
    full: Rc<Vec<[Vec<String>; 2]>>,
    pub(super) natural: Rc<Vec<Rc<Merges>>>,
    pub(super) non_null_exprs: Rc<FxHashSet<ExprKey>>,
    pub(super) group_exprs: Rc<FxHashSet<ExprKey>>,
    any_non_null: Rc<BTreeSet<AnyOf>>,
    pub(super) grouped: bool,
    pub(super) by_sets: bool,
    pub(super) one_group: bool,
    pub(super) given_rows: bool,
    pub(super) lockstep: bool,
    rolled_up: Rc<Columns>,
    pub(super) rolled_up_merged: Rc<BTreeSet<AnyOf>>,
    pub(super) rolled_up_exprs: Rc<FxHashSet<ExprKey>>,
    values: Layers<Vec<Value>>,
    null: Layers<()>,
    contradicted: bool,
    pub(super) cases: Rc<Vec<Learned>>,
    pub(super) relies_on_checks: bool,
}

thread_local! {
    static NOTHING: Facts = Facts {
        null_extended: Rc::default(),
        non_null: Layers::default(),
        present: Rc::default(),
        matched: Rc::default(),
        full: Rc::default(),
        natural: Rc::default(),
        non_null_exprs: Rc::default(),
        group_exprs: Rc::default(),
        any_non_null: Rc::default(),
        grouped: false,
        by_sets: false,
        one_group: false,
        given_rows: false,
        lockstep: false,
        rolled_up: Rc::default(),
        rolled_up_merged: Rc::default(),
        rolled_up_exprs: Rc::default(),
        values: Layers::default(),
        null: Layers::default(),
        contradicted: false,
        cases: Rc::default(),
        relies_on_checks: false,
    };
}

impl Default for Facts {
    fn default() -> Self {
        NOTHING.with(Clone::clone)
    }
}

const OUTER: &str = " (outer)";

pub(super) fn shown(reference: &str) -> &str {
    reference.trim_end_matches(OUTER)
}

pub(super) struct Shadow(FxHashSet<String>);

impl Shadow {
    pub(super) fn of(from: &[TableWithJoins]) -> Self {
        Shadow(relations(from).filter_map(relation_name).collect())
    }

    pub(super) fn hides(&self, reference: &str) -> bool {
        self.0.contains(shown(reference))
    }

    pub(super) fn name(&self, reference: String) -> String {
        match self.hides(&reference) {
            true => reference + OUTER,
            false => reference,
        }
    }

    fn pairs(&self, pairs: Vec<(String, String)>) -> Vec<(String, String)> {
        let mut pairs: Vec<_> = (pairs.into_iter())
            .map(|(reference, column)| (self.name(reference), column))
            .collect();
        pairs.sort_unstable();
        pairs
    }

    fn rename<V: Clone>(&self, map: &mut Rc<FxHashMap<String, V>>) {
        if map.keys().any(|reference| self.hides(reference)) {
            let known = std::mem::take(Rc::make_mut(map)).into_iter();
            *map = Rc::new(known.map(|(r, value)| (self.name(r), value)).collect());
        }
    }
}

impl Facts {
    pub(super) fn join(&mut self, extended: Vec<String>) {
        if !extended.is_empty() {
            let counts = Rc::make_mut(&mut self.null_extended);
            for reference in extended {
                *counts.entry(reference).or_default() += 1;
            }
        }
    }

    pub(super) fn join_all(&mut self, joins: Joins) {
        self.join(joins.extended);
        self.join_matched(joins.matched);
        if !joins.full.is_empty() {
            Rc::make_mut(&mut self.full).extend(joins.full);
        }
    }

    pub(super) fn joins_in_full(&self) -> bool {
        !self.full.is_empty()
    }

    pub(super) fn one_is_present<'r>(&self, mut references: Vec<&'r str>) -> Vec<&'r str> {
        references.sort_unstable();
        references.dedup();
        let read = |side: &[String], of: &[&str]| side.iter().any(|r| of.contains(&r.as_str()));
        loop {
            let across: Vec<&[Vec<String>; 2]> = (self.full.iter())
                .filter(|sides| sides.iter().all(|side| read(side, &references)))
                .collect();
            let before = references.len();
            references.retain(|reference| {
                let joined = across.iter().filter(|sides| {
                    let mut sides = sides.iter().flatten();
                    sides.any(|joined| joined == reference)
                });
                self.null_extended.get(*reference) == Some(&joined.count())
            });
            if references.len() == before {
                return references;
            }
        }
    }

    pub(super) fn without_joins(&self) -> Self {
        Self {
            null_extended: Rc::default(),
            ..self.clone()
        }
    }

    pub(super) fn without_exprs(&self) -> Self {
        Self {
            non_null_exprs: Rc::default(),
            group_exprs: Rc::default(),
            ..self.clone()
        }
    }

    fn join_matched(&mut self, matched: Vec<Matched>) {
        if !matched.is_empty() {
            let by_reference = Rc::make_mut(&mut self.matched);
            for (reference, key) in matched {
                by_reference.entry(reference).or_default().push(key);
            }
        }
    }

    pub(super) fn is_null_extended(&self, reference: &str) -> bool {
        self.null_extended.contains_key(reference)
            && !self.present.contains(reference)
            && !self.matched.get(reference).is_some_and(|keys| {
                keys.iter()
                    .any(|key| key.iter().all(|(r, c)| self.is_non_null(r, c)))
            })
    }

    pub(super) fn is_non_null(&self, reference: &str, column: &str) -> bool {
        self.non_null.has(reference, column)
    }

    pub(super) fn is_rolled_up(&self, reference: &str, column: &str) -> bool {
        has(&self.rolled_up, reference, column)
    }

    pub(super) fn one_is_non_null(&self, keys: &[(&str, &str)]) -> bool {
        self.any_non_null.iter().any(|any| {
            any.iter()
                .all(|(r, c)| keys.contains(&(r, c)) && !self.is_rolled_up(r, c))
        })
    }

    pub(super) fn is_null(&self, reference: &str, column: &str) -> bool {
        self.null.has(reference, column)
    }

    pub(super) fn null_columns<'a>(&'a self, reference: &'a str) -> impl Iterator<Item = &'a str> {
        self.null.columns(reference)
    }

    pub(super) fn knows_null(&self) -> bool {
        !self.null.is_empty()
    }

    pub(super) fn allowed_values(&self, reference: &str, column: &str) -> Option<&[Value]> {
        self.values.get(reference, column).map(Vec::as_slice)
    }

    pub(super) fn present(&mut self, references: impl IntoIterator<Item = String>) {
        Rc::make_mut(&mut self.present).extend(references);
    }

    pub(super) fn roll_up(&mut self, reference: String, column: String) {
        Rc::make_mut(&mut self.rolled_up)
            .entry(reference)
            .or_default()
            .insert(column);
    }

    pub(super) fn lift(mut self, proven: Learned) -> Self {
        let rolled_up = Rc::make_mut(&mut self.rolled_up);
        (proven.columns.into_iter()).for_each(|(reference, column)| {
            if let Some(columns) = rolled_up.get_mut(&reference) {
                columns.remove(&column);
            }
        });
        if !self.rolled_up_merged.is_disjoint(&proven.any) {
            Rc::make_mut(&mut self.rolled_up_merged).retain(|keys| !proven.any.contains(keys));
        }
        self.group_exprs = Rc::new(proven.exprs);
        self
    }

    pub(super) fn is_grouped_by_sets(&self) -> bool {
        !(self.rolled_up.is_empty()
            && self.rolled_up_merged.is_empty()
            && self.rolled_up_exprs.is_empty())
    }

    pub(super) fn contradicts(&self) -> bool {
        self.contradicted
    }

    pub(super) fn column(&self, reference: &str, column: &str, declared: Nulls) -> Nulls {
        let rolled = self.is_rolled_up(reference, column);
        if !rolled && self.is_non_null(reference, column) {
            return declared.narrowed();
        }
        if rolled || self.is_null_extended(reference) {
            Nulls::NULLABLE
        } else {
            declared
        }
    }

    pub(super) fn hide(&mut self, by: &Shadow) {
        by.rename(&mut self.null_extended);
        by.rename(&mut self.rolled_up);
        let (hides, name) = (|r: &str| by.hides(r), |r: String| by.name(r));
        self.non_null.rename(hides, name);
        self.null.rename(hides, name);
        self.values.rename(hides, name);
        by.rename(&mut self.matched);
        if !self.present.is_empty() {
            let present = std::mem::take(Rc::make_mut(&mut self.present));
            self.present = Rc::new(present.into_iter().map(|r| by.name(r)).collect());
        }
        let mut matched = self.matched.values().flatten().flatten();
        if matched.any(|(r, _)| by.hides(r)) {
            let keys = Rc::make_mut(&mut self.matched).values_mut().flatten();
            keys.for_each(|key| *key = by.pairs(std::mem::take(key)));
        }
        if self.full.iter().flatten().flatten().any(|r| by.hides(r)) {
            let sides = Rc::make_mut(&mut self.full).iter_mut().flatten().flatten();
            sides.for_each(|r| *r = by.name(std::mem::take(r)));
        }
        for merges in Rc::make_mut(&mut self.natural) {
            *merges = merges.hidden(by);
        }
        for any in [&mut self.any_non_null, &mut self.rolled_up_merged] {
            if any.iter().flatten().any(|(r, _)| by.hides(r)) {
                let renamed = std::mem::take(Rc::make_mut(any)).into_iter();
                *any = Rc::new(renamed.map(|keys| by.pairs(keys)).collect());
            }
        }
    }

    pub(super) fn forget_exprs(&mut self) {
        self.non_null_exprs = Rc::default();
        self.group_exprs = Rc::default();
        self.rolled_up_exprs = Rc::default();
        self.cases = Rc::default();
    }

    pub(super) fn ungrouped_rows(&self) -> Facts {
        Facts {
            rolled_up: Rc::default(),
            rolled_up_merged: Rc::default(),
            by_sets: false,
            rolled_up_exprs: Rc::default(),
            ..self.clone()
        }
    }
}

#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Learned {
    pub(super) columns: FxHashSet<(String, String)>,
    pub(super) present: FxHashSet<String>,
    pub(super) exprs: FxHashSet<ExprKey>,
    pub(super) any: BTreeSet<AnyOf>,
    pub(super) values: Values,
    pub(super) null: FxHashSet<(String, String)>,
    pub(super) relies_on_checks: bool,
}

fn has(columns: &Columns, reference: &str, column: &str) -> bool {
    columns
        .get(reference)
        .is_some_and(|columns| columns.contains(column))
}

fn extend_set<T: Eq + std::hash::Hash, S: std::hash::BuildHasher>(
    into: &mut HashSet<T, S>,
    mut other: HashSet<T, S>,
) {
    if other.len() > into.len() {
        std::mem::swap(into, &mut other);
    }
    into.extend(other);
}

pub(super) type ColumnValues = (String, String, Vec<Value>);

pub(super) fn restrict(known: &mut Values, found: impl IntoIterator<Item = ColumnValues>) {
    for (reference, column, values) in found {
        restrict_column(known.entry(reference).or_default(), column, values);
    }
}

pub(super) fn restricted(found: impl IntoIterator<Item = ColumnValues>) -> Values {
    let mut known = Values::default();
    restrict(&mut known, found);
    known
}

fn restrict_all(known: &mut Values, found: Values) {
    for (reference, columns) in found {
        let known = known.entry(reference).or_default();
        for (column, values) in columns {
            restrict_column(known, column, values);
        }
    }
}

fn restrict_column(known: &mut FxHashMap<String, Vec<Value>>, column: String, values: Vec<Value>) {
    match known.entry(column) {
        Entry::Occupied(mut seen) => {
            let seen = seen.get_mut();
            *seen = crate::values::intersect(std::mem::take(seen), &values);
        }
        Entry::Vacant(slot) => {
            slot.insert(values);
        }
    }
}

impl Learned {
    pub(super) fn columns(columns: Vec<(String, String)>) -> Self {
        Learned {
            columns: columns.into_iter().collect(),
            ..Learned::default()
        }
    }

    pub(super) fn without(mut self, columns: &[(String, String)]) -> Self {
        self.columns.retain(|pair| !columns.contains(pair));
        self.null.retain(|pair| !columns.contains(pair));
        for (reference, column) in columns {
            if let Some(known) = self.values.get_mut(reference) {
                known.remove(column);
                if known.is_empty() {
                    self.values.remove(reference);
                }
            }
        }
        self.any
            .retain(|any| !any.iter().any(|pair| columns.contains(pair)));
        self.exprs.clear();
        self
    }

    pub(super) fn limits_values(&self) -> bool {
        !self.values.is_empty()
    }

    pub(super) fn contradicts(&self) -> bool {
        self.null.iter().any(|pair| self.columns.contains(pair))
            || self.values.iter().any(|(r, columns)| {
                columns.iter().any(|(c, values)| {
                    values.is_empty() && self.columns.contains(&(r.clone(), c.clone()))
                })
            })
    }

    pub(super) fn union(mut self, other: Learned) -> Learned {
        extend_set(&mut self.columns, other.columns);
        extend_set(&mut self.present, other.present);
        extend_set(&mut self.exprs, other.exprs);
        self.any.extend(other.any);
        extend_set(&mut self.null, other.null);
        restrict_all(&mut self.values, other.values);
        self.relies_on_checks |= other.relies_on_checks;
        self
    }

    fn intersect(self, other: &Learned) -> Learned {
        Learned {
            relies_on_checks: self.relies_on_checks || other.relies_on_checks,
            values: self.values,
            columns: self
                .columns
                .into_iter()
                .filter(|pair| other.columns.contains(pair))
                .collect(),
            present: self
                .present
                .into_iter()
                .filter(|reference| other.present.contains(reference))
                .collect(),
            exprs: self
                .exprs
                .into_iter()
                .filter(|expr| other.exprs.contains(expr))
                .collect(),
            any: (self.any.into_iter())
                .filter(|any| other.any.contains(any))
                .collect(),
            null: self
                .null
                .into_iter()
                .filter(|pair| other.null.contains(pair))
                .collect(),
        }
    }
}

pub(super) fn merge(cases: Vec<Learned>) -> Learned {
    let mut cases = cases.into_iter();
    let mut all = cases.next().unwrap_or_default();
    let mut union: ByColumn<(Vec<Value>, FxHashSet<Value>)> = std::mem::take(&mut all.values)
        .into_iter()
        .map(|(reference, columns)| {
            let columns = columns.into_iter().map(|(column, values)| {
                let seen = values.iter().cloned().collect();
                (column, (values, seen))
            });
            (reference, columns.collect())
        })
        .collect();
    for case in cases {
        union.retain(|reference, columns| {
            let others = case.values.get(reference);
            columns.retain(|column, (values, seen)| {
                let Some(others) = others.and_then(|others| others.get(column)) else {
                    return false;
                };
                for value in others {
                    if seen.insert(value.clone()) {
                        values.push(value.clone());
                    }
                }
                true
            });
            !columns.is_empty()
        });
        all = all.intersect(&case);
    }
    all.values = union
        .into_iter()
        .map(|(reference, columns)| {
            let columns = columns
                .into_iter()
                .map(|(column, (values, _))| (column, values));
            (reference, columns.collect())
        })
        .collect();
    all
}

impl Facts {
    pub(super) fn with(&self, learned: Learned) -> Facts {
        self.clone().and(learned)
    }

    pub(super) fn knows_exprs(&self) -> bool {
        !(self.non_null_exprs.is_empty()
            && self.group_exprs.is_empty()
            && self.rolled_up_exprs.is_empty())
    }

    fn never_null(&mut self, reference: String, column: String) {
        if !self.non_null.has(&reference, &column) {
            self.contradicted |= self.null.has(&reference, &column)
                || (self.values.get(&reference, &column)).is_some_and(Vec::is_empty);
            self.non_null.insert(reference, column, ());
        }
    }

    fn always_null(&mut self, reference: String, column: String) {
        if !self.null.has(&reference, &column) {
            self.contradicted |= self.non_null.has(&reference, &column);
            self.null.insert(reference, column, ());
        }
    }

    fn one_of(&mut self, reference: &str, column: String, values: Vec<Value>) {
        let values = match self.values.get(reference, &column) {
            Some(seen) => crate::values::intersect(seen.clone(), &values),
            None => values,
        };
        self.contradicted |= values.is_empty() && self.non_null.has(reference, &column);
        self.values.insert(reference.to_string(), column, values);
    }

    pub(super) fn and(mut self, learned: Learned) -> Facts {
        let alone = learned.any.iter().filter(|any| any.len() == 1);
        let non_null = alone.flatten().cloned().chain(learned.columns);
        non_null.for_each(|(reference, column)| self.never_null(reference, column));
        if learned.present.iter().any(|r| !self.present.contains(r)) {
            Rc::make_mut(&mut self.present).extend(learned.present);
        }
        let exprs: Vec<ExprKey> = learned
            .exprs
            .into_iter()
            .filter(|expr| !self.non_null_exprs.contains(expr))
            .collect();
        if !exprs.is_empty() {
            Rc::make_mut(&mut self.non_null_exprs).extend(exprs);
        }
        if learned
            .any
            .iter()
            .any(|any| !self.any_non_null.contains(any))
        {
            Rc::make_mut(&mut self.any_non_null).extend(learned.any);
        }
        (learned.values.into_iter()).for_each(|(reference, columns)| {
            (columns.into_iter()).for_each(|(column, values)| {
                self.one_of(&reference, column, values);
            });
        });
        (learned.null.into_iter()).for_each(|(reference, column)| {
            self.always_null(reference, column);
        });
        self.relies_on_checks |= learned.relies_on_checks;
        self
    }

    pub(super) fn with_cases(&self, mut cases: Vec<Learned>) -> Facts {
        if cases.len() == 1 {
            return self.with(cases.remove(0));
        }
        let mut facts = self.with(merge(cases.clone()));
        facts.cases = Rc::new(cases);
        facts
    }

    pub(super) fn limits_values(&self) -> bool {
        !self.values.is_empty()
    }

    pub(super) fn cases(&self) -> impl Iterator<Item = Facts> + '_ {
        self.cases.iter().map(|case| {
            let mut facts = self.with(case.clone());
            facts.cases = Rc::default();
            facts
        })
    }
}
