use std::collections::HashSet;
use std::rc::Rc;

use rustc_hash::{FxHashMap, FxHashSet};

use super::hashing::ExprKey;
use crate::column::Nullability;
use crate::values::Value;

pub(super) type Matched = (String, Vec<(String, String)>);

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Facts {
    null_extended: Rc<Vec<String>>,
    pub(super) non_null: Rc<FxHashMap<String, FxHashSet<String>>>,
    pub(super) present: Rc<Vec<String>>,
    matched: Rc<Vec<Matched>>,
    pub(super) non_null_exprs: Rc<FxHashSet<ExprKey>>,
    pub(super) grouped: bool,
    pub(super) one_group: bool,
    pub(super) lockstep: bool,
    pub(super) rolled_up: Rc<Vec<(String, String)>>,
    pub(super) rolled_up_exprs: Rc<FxHashSet<ExprKey>>,
    pub(super) values: Rc<Vec<ColumnValues>>,
    pub(super) null: Rc<Vec<(String, String)>>,
    pub(super) cases: Rc<Vec<Learned>>,
}

thread_local! {
    static NO_FACTS: Facts = Facts {
        null_extended: Rc::default(),
        non_null: Rc::default(),
        present: Rc::default(),
        matched: Rc::default(),
        non_null_exprs: Rc::default(),
        grouped: false,
        one_group: false,
        lockstep: false,
        rolled_up: Rc::default(),
        rolled_up_exprs: Rc::default(),
        values: Rc::default(),
        null: Rc::default(),
        cases: Rc::default(),
    };
}

impl Default for Facts {
    fn default() -> Self {
        NO_FACTS.with(Facts::clone)
    }
}

impl Facts {
    pub(super) fn join(&mut self, extended: Vec<String>) {
        Rc::make_mut(&mut self.null_extended).extend(extended);
    }

    pub(super) fn extensions(&self, reference: &str) -> usize {
        self.null_extended
            .iter()
            .filter(|r| *r == reference)
            .count()
    }

    pub(super) fn without_joins(&self) -> Self {
        Self {
            null_extended: Rc::default(),
            ..self.clone()
        }
    }

    pub(super) fn join_matched(&mut self, matched: Vec<Matched>) {
        if !matched.is_empty() {
            Rc::make_mut(&mut self.matched).extend(matched);
        }
    }

    pub(super) fn is_null_extended(&self, reference: &str) -> bool {
        self.null_extended.iter().any(|r| r == reference)
            && !self.present.iter().any(|r| r == reference)
            && !self
                .matched
                .iter()
                .any(|(r, key)| r == reference && key.iter().all(|(r, c)| self.is_non_null(r, c)))
    }

    pub(super) fn is_non_null(&self, reference: &str, column: &str) -> bool {
        self.non_null
            .get(reference)
            .is_some_and(|columns| columns.contains(column))
    }

    pub(super) fn contradicts(&self) -> bool {
        self.null.iter().any(|(r, c)| self.is_non_null(r, c))
            || self
                .values
                .iter()
                .any(|(r, c, values)| values.is_empty() && self.is_non_null(r, c))
    }

    pub(super) fn column(
        &self,
        reference: &str,
        column: &str,
        declared: Nullability,
    ) -> Nullability {
        let rolled = self
            .rolled_up
            .iter()
            .any(|(r, c)| r == reference && c == column);
        if rolled {
            Nullability::Nullable
        } else if self.is_non_null(reference, column) {
            Nullability::NonNull
        } else if self.is_null_extended(reference) {
            Nullability::Nullable
        } else {
            declared
        }
    }

    pub(super) fn without(&mut self, shadowed: impl Fn(&String) -> bool) {
        fn forget<T: Clone>(list: &mut Rc<Vec<T>>, gone: impl Fn(&T) -> bool) {
            if list.iter().any(&gone) {
                Rc::make_mut(list).retain(|item| !gone(item));
            }
        }
        forget(&mut self.null_extended, |r| shadowed(r));
        if self.non_null.keys().any(&shadowed) {
            Rc::make_mut(&mut self.non_null).retain(|r, _| !shadowed(r));
        }
        forget(&mut self.present, |r| shadowed(r));
        forget(&mut self.matched, |(r, key)| {
            shadowed(r) || key.iter().any(|(r, _)| shadowed(r))
        });
        forget(&mut self.rolled_up, |(r, _)| shadowed(r));
        forget(&mut self.values, |(r, _, _)| shadowed(r));
        forget(&mut self.null, |(r, _)| shadowed(r));
        self.non_null_exprs = Rc::default();
        self.rolled_up_exprs = Rc::default();
        self.cases = Rc::default();
    }

    pub(super) fn ungrouped_rows(&self) -> Facts {
        Facts {
            rolled_up: Rc::default(),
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
    pub(super) values: Vec<ColumnValues>,
    pub(super) null: FxHashSet<(String, String)>,
}

fn add<T: Clone + PartialEq>(into: &mut Rc<Vec<T>>, learned: impl IntoIterator<Item = T>) {
    let new: Vec<T> = learned
        .into_iter()
        .filter(|item| !into.contains(item))
        .collect();
    if !new.is_empty() {
        Rc::make_mut(into).extend(new);
    }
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

pub(super) fn restrict(
    known: &mut Vec<ColumnValues>,
    found: impl IntoIterator<Item = ColumnValues>,
) {
    for (reference, column, values) in found {
        match known
            .iter_mut()
            .find(|(r, c, _)| *r == reference && *c == column)
        {
            Some((_, _, seen)) => *seen = crate::values::intersect(std::mem::take(seen), &values),
            None => known.push((reference, column, values)),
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
        self.values.retain(|(r, c, _)| {
            !columns
                .iter()
                .any(|(reference, column)| r == reference && c == column)
        });
        self.exprs.clear();
        self
    }

    pub(super) fn limits_values(&self) -> bool {
        !self.values.is_empty()
    }

    pub(super) fn contradicts(&self) -> bool {
        self.null.iter().any(|pair| self.columns.contains(pair))
            || self.values.iter().any(|(r, c, values)| {
                values.is_empty() && self.columns.contains(&(r.clone(), c.clone()))
            })
    }

    pub(super) fn union(mut self, other: Learned) -> Learned {
        extend_set(&mut self.columns, other.columns);
        extend_set(&mut self.present, other.present);
        extend_set(&mut self.exprs, other.exprs);
        extend_set(&mut self.null, other.null);
        restrict(&mut self.values, other.values);
        self
    }

    fn intersect(self, other: &Learned) -> Learned {
        let values = self
            .values
            .iter()
            .filter_map(|(reference, column, values)| {
                let (_, _, others) = other
                    .values
                    .iter()
                    .find(|(r, c, _)| r == reference && c == column)?;
                Some((
                    reference.clone(),
                    column.clone(),
                    crate::values::union(values.clone(), others.clone()),
                ))
            })
            .collect();
        Learned {
            values,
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
            null: self
                .null
                .into_iter()
                .filter(|pair| other.null.contains(pair))
                .collect(),
        }
    }
}

pub(super) fn merge(cases: Vec<Learned>) -> Learned {
    cases
        .into_iter()
        .reduce(|all, case| all.intersect(&case))
        .unwrap_or_default()
}

impl Facts {
    pub(super) fn with(&self, learned: Learned) -> Facts {
        self.clone().and(learned)
    }

    pub(super) fn and(mut self, learned: Learned) -> Facts {
        let columns: Vec<(String, String)> = learned
            .columns
            .into_iter()
            .filter(|(r, c)| !self.is_non_null(r, c))
            .collect();
        if !columns.is_empty() {
            let non_null = Rc::make_mut(&mut self.non_null);
            for (reference, column) in columns {
                non_null.entry(reference).or_default().insert(column);
            }
        }
        add(&mut self.present, learned.present);
        let exprs: Vec<ExprKey> = learned
            .exprs
            .into_iter()
            .filter(|expr| !self.non_null_exprs.contains(expr))
            .collect();
        if !exprs.is_empty() {
            Rc::make_mut(&mut self.non_null_exprs).extend(exprs);
        }
        if !learned.values.is_empty() {
            restrict(Rc::make_mut(&mut self.values), learned.values);
        }
        add(&mut self.null, learned.null);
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
