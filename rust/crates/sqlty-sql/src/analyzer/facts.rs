use std::collections::hash_map::Entry;
use std::collections::BTreeSet;
use std::hash::Hash;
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

#[derive(Clone, Default, PartialEq, Eq)]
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
    static EMPTY: Facts = Facts::default();
    static NOTHING: Learned = Learned {
        columns: Rc::default(),
        present: Rc::default(),
        exprs: Rc::default(),
        any: BTreeSet::new(),
        values: Rc::default(),
        null: Rc::default(),
        relies_on_checks: false,
    };
}

const OUTER: &str = " (outer)";

pub(super) fn shown(mut reference: &str) -> &str {
    while let Some(inner) = reference.strip_suffix(OUTER) {
        reference = inner;
    }
    reference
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
    pub(super) fn empty() -> Self {
        EMPTY.with(Clone::clone)
    }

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
        Rc::unwrap_or_clone(proven.columns)
            .into_iter()
            .for_each(|(reference, column)| {
                if let Some(columns) = rolled_up.get_mut(&reference) {
                    columns.remove(&column);
                }
            });
        if !self.rolled_up_merged.is_disjoint(&proven.any) {
            Rc::make_mut(&mut self.rolled_up_merged).retain(|keys| !proven.any.contains(keys));
        }
        self.group_exprs = proven.exprs;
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

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Learned {
    pub(super) columns: Rc<FxHashSet<(String, String)>>,
    pub(super) present: Rc<FxHashSet<String>>,
    pub(super) exprs: Rc<FxHashSet<ExprKey>>,
    pub(super) any: BTreeSet<AnyOf>,
    pub(super) values: Rc<Values>,
    pub(super) null: Rc<FxHashSet<(String, String)>>,
    pub(super) relies_on_checks: bool,
}

fn has(columns: &Columns, reference: &str, column: &str) -> bool {
    columns
        .get(reference)
        .is_some_and(|columns| columns.contains(column))
}

fn unite<T: Clone + Eq + Hash>(into: &mut Rc<FxHashSet<T>>, mut other: Rc<FxHashSet<T>>) {
    if other.len() > into.len() {
        std::mem::swap(into, &mut other);
    }
    if !other.is_subset(into) {
        Rc::make_mut(into).extend(Rc::unwrap_or_clone(other));
    }
}

fn keep<T: Clone + Eq + Hash>(known: &mut Rc<FxHashSet<T>>, kept: impl Fn(&T) -> bool) {
    if !known.is_empty() {
        Rc::make_mut(known).retain(kept);
    }
}

fn keep_common<T: Clone + Eq + Hash>(known: &mut Rc<FxHashSet<T>>, other: &FxHashSet<T>) {
    if !known.is_subset(other) {
        keep(known, |item| other.contains(item));
    }
}

pub(super) type ColumnValues = (String, String, Vec<Value>);

fn restrict(known: &mut Values, found: impl IntoIterator<Item = ColumnValues>) {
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

impl Default for Learned {
    fn default() -> Self {
        NOTHING.with(Clone::clone)
    }
}

impl Learned {
    pub(super) fn columns(columns: Vec<(String, String)>) -> Self {
        Learned {
            columns: Rc::new(columns.into_iter().collect()),
            ..Learned::default()
        }
    }

    pub(super) fn without(mut self, columns: &[(String, String)]) -> Self {
        keep(&mut self.columns, |pair| !columns.contains(pair));
        keep(&mut self.null, |pair| !columns.contains(pair));
        let limits = |(r, c): &(String, String)| {
            (self.values.get(r)).is_some_and(|known| known.contains_key(c))
        };
        if columns.iter().any(limits) {
            let values = Rc::make_mut(&mut self.values);
            for (reference, column) in columns {
                if let Some(known) = values.get_mut(reference) {
                    known.remove(column);
                }
            }
            values.retain(|_, known| !known.is_empty());
        }
        self.any
            .retain(|any| !any.iter().any(|pair| columns.contains(pair)));
        self.exprs = Rc::default();
        self
    }

    pub(super) fn retain(&mut self, kept: impl Fn(&String) -> bool) {
        keep(&mut self.columns, |(r, _)| kept(r));
        keep(&mut self.present, &kept);
        keep(&mut self.null, |(r, _)| kept(r));
        self.any.retain(|any| any.iter().all(|(r, _)| kept(r)));
        if !self.values.is_empty() {
            Rc::make_mut(&mut self.values).retain(|r, _| kept(r));
        }
        self.exprs = Rc::default();
    }

    pub(super) fn limit(&mut self, found: Option<ColumnValues>) {
        if found.is_some() {
            restrict(Rc::make_mut(&mut self.values), found);
        }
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
        unite(&mut self.columns, other.columns);
        unite(&mut self.present, other.present);
        unite(&mut self.exprs, other.exprs);
        self.any.extend(other.any);
        unite(&mut self.null, other.null);
        if self.values.is_empty() {
            self.values = other.values;
        } else if !other.values.is_empty() {
            let values = Rc::unwrap_or_clone(other.values);
            restrict_all(Rc::make_mut(&mut self.values), values);
        }
        self.relies_on_checks |= other.relies_on_checks;
        self
    }

    fn intersect(mut self, other: &Learned) -> Learned {
        keep_common(&mut self.columns, &other.columns);
        keep_common(&mut self.present, &other.present);
        keep_common(&mut self.exprs, &other.exprs);
        keep_common(&mut self.null, &other.null);
        self.any.retain(|any| other.any.contains(any));
        self.relies_on_checks |= other.relies_on_checks;
        self
    }
}

pub(super) fn merge(cases: Vec<Learned>) -> Learned {
    let mut cases = cases.into_iter();
    let mut all = cases.next().unwrap_or_default();
    if all.values.is_empty() {
        return cases.fold(all, |all, case| all.intersect(&case));
    }
    let mut union: ByColumn<(Vec<Value>, FxHashSet<Value>)> =
        Rc::unwrap_or_clone(std::mem::take(&mut all.values))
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
    let union = union
        .into_iter()
        .map(|(reference, columns)| {
            let columns = columns
                .into_iter()
                .map(|(column, (values, _))| (column, values));
            (reference, columns.collect())
        })
        .collect();
    all.values = Rc::new(union);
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
        let non_null = alone
            .flatten()
            .cloned()
            .chain(Rc::unwrap_or_clone(learned.columns));
        non_null.for_each(|(reference, column)| self.never_null(reference, column));
        if learned.present.iter().any(|r| !self.present.contains(r)) {
            Rc::make_mut(&mut self.present).extend(Rc::unwrap_or_clone(learned.present));
        }
        unite(&mut self.non_null_exprs, learned.exprs);
        if learned
            .any
            .iter()
            .any(|any| !self.any_non_null.contains(any))
        {
            Rc::make_mut(&mut self.any_non_null).extend(learned.any);
        }
        Rc::unwrap_or_clone(learned.values)
            .into_iter()
            .for_each(|(reference, columns)| {
                (columns.into_iter()).for_each(|(column, values)| {
                    self.one_of(&reference, column, values);
                });
            });
        Rc::unwrap_or_clone(learned.null)
            .into_iter()
            .for_each(|(reference, column)| {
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
