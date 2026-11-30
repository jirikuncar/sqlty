//! Narrowing: what a condition proves about NULLs.
//!
//! A row that survives `WHERE x IS NOT NULL`, or `WHERE x = 1`, or an inner join's
//! `ON a.id = b.a_id`, has a non-null `x`. The same holds inside the conditions
//! themselves: the right side of `a AND b` is read where `a` is true, that of `a OR b`
//! where `a` is false, and a `CASE` branch where its `WHEN` holds and the earlier ones do
//! not.
//!
//! What a condition proves is a [`Learned`] set of columns and expressions. A
//! non-null column of a null-extended relation also proves the relation present, which
//! [`Facts`] reads as no longer null-extended.
//!
//! A condition can hold in several ways: `a IS NOT NULL OR c IS NOT NULL` proves `a` in
//! one and `c` in the other, and nothing about either in both. [`Analyzer::learn_cases`]
//! keeps each way, a disjunction of [`Learned`] conjunctions, and drops the ways that
//! contradict themselves (`a IS NULL AND a IS NOT NULL`), so that `COALESCE(a, c)` is
//! known not NULL under it. Past [`MAX_CASES`] ways, they merge into what all of them
//! prove.

use std::collections::HashSet;
use std::rc::Rc;

use sqlparser::ast::InTarget;
use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions_mut, BinaryOperator, Expr, Ident, Join, JoinConstraint, JoinOperator, Query,
    Select, SetExpr, TableFactor, TableWithJoins, UnaryOperator,
};

use super::dialect::SqlDialect;
use super::functions::{function_name, positional_args};
use super::hashing::ExprKey;
use super::inference::FunctionNullability;
use super::json::is_null_literal;
use super::nullability::{rows_pass_where, Facts, Nullability};
use super::query::Analyzer;
use super::registry::{lookup, Behavior};
use super::scope::Scope;
use crate::catalog::{fold, folded};
use crate::diagnostics::Rule;
use crate::values::Value;
use rustc_hash::FxHashSet;

/// Columns and expressions proven not NULL.
#[derive(Clone, Default, PartialEq, Eq)]
pub(super) struct Learned {
    /// `(reference, column)` pairs.
    columns: FxHashSet<(String, String)>,
    /// References whose relation has a row, because a column of it is not NULL.
    present: FxHashSet<String>,
    /// Expressions such as `doc -> 'k'`.
    exprs: FxHashSet<ExprKey>,
    /// `(reference, column, values)`: the values `col = 'x'` or `col IN (...)` leaves.
    values: Vec<ColumnValues>,
    /// `(reference, column)` pairs proven NULL, by `col IS NULL`.
    null: FxHashSet<(String, String)>,
}

/// `into` with the items of `learned` it lacks. A shared list is copied only for a new one:
/// facts a `CASE` relearns at each `WHEN` would copy all of them each time.
fn add<T: Clone + PartialEq>(into: &mut Rc<Vec<T>>, learned: impl IntoIterator<Item = T>) {
    let new: Vec<T> = learned
        .into_iter()
        .filter(|item| !into.contains(item))
        .collect();
    if !new.is_empty() {
        Rc::make_mut(into).extend(new);
    }
}

/// `into` with `other` added, moving the smaller set into the larger.
fn extend_set<T: Eq + std::hash::Hash, S: std::hash::BuildHasher>(
    into: &mut HashSet<T, S>,
    mut other: HashSet<T, S>,
) {
    if other.len() > into.len() {
        std::mem::swap(into, &mut other);
    }
    into.extend(other);
}

/// The values a column of a relation is limited to.
pub(super) type ColumnValues = (String, String, Vec<Value>);

/// `known` with `found` added: the sets of one column intersect, as `AND` does.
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
    /// `(reference, column)` pairs known not to be NULL, and nothing else.
    pub(super) fn columns(columns: Vec<(String, String)>) -> Self {
        Learned {
            columns: columns.into_iter().collect(),
            ..Learned::default()
        }
    }

    /// This, minus what it says about the `(reference, column)` pairs of `columns`, which
    /// an UPDATE overwrites. Expressions may read them, so none is kept.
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

    /// Whether this limits the values of a column.
    pub(super) fn limits_values(&self) -> bool {
        !self.values.is_empty()
    }

    /// Whether no row can satisfy this: a column is proven both NULL and not NULL, or
    /// proven not NULL and limited to no values.
    fn contradicts(&self) -> bool {
        self.null.iter().any(|pair| self.columns.contains(pair))
            || self.values.iter().any(|(r, c, values)| {
                values.is_empty() && self.columns.contains(&(r.clone(), c.clone()))
            })
    }

    fn union(mut self, other: Learned) -> Learned {
        extend_set(&mut self.columns, other.columns);
        extend_set(&mut self.present, other.present);
        extend_set(&mut self.exprs, other.exprs);
        extend_set(&mut self.null, other.null);
        restrict(&mut self.values, other.values);
        self
    }

    /// What both hold: facts that follow from either side of an `OR`.
    fn intersect(self, other: &Learned) -> Learned {
        // A column limited on both sides takes the values of either.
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

/// The most ways a condition holds that [`Analyzer::learn_cases`] keeps apart.
const MAX_CASES: usize = 32;

/// What all of `cases` prove: what a condition proves whichever way it holds.
pub(super) fn merge(cases: Vec<Learned>) -> Learned {
    cases
        .into_iter()
        .reduce(|all, case| all.intersect(&case))
        .unwrap_or_default()
}

/// The ways both `left` and `right` hold: each way of one with each way of the other.
fn both(mut left: Vec<Learned>, mut right: Vec<Learned>) -> Vec<Learned> {
    if let ([_], [_]) = (left.as_slice(), right.as_slice()) {
        let (l, r) = (left.remove(0), right.remove(0));
        return vec![l.union(r)];
    }
    let mut cases = Vec::with_capacity(left.len() * right.len());
    for l in &left {
        for r in &right {
            cases.push(l.clone().union(r.clone()));
        }
    }
    possible(cases)
}

/// The ways `left` or `right` holds.
fn either(mut left: Vec<Learned>, right: Vec<Learned>) -> Vec<Learned> {
    left.extend(right);
    possible(left)
}

/// `cases` without the ones no row satisfies, unless none is left, merged past
/// [`MAX_CASES`].
fn possible(mut cases: Vec<Learned>) -> Vec<Learned> {
    if cases.iter().any(|case| !case.contradicts()) {
        cases.retain(|case| !case.contradicts());
    }
    if cases.len() > MAX_CASES {
        return vec![merge(cases)];
    }
    cases
}

impl Facts {
    /// These facts and what a condition proved.
    pub(super) fn with(&self, learned: Learned) -> Facts {
        self.clone().and(learned)
    }

    /// [`Facts::with`], adding in place to the lists no other facts share.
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

    /// These facts and what the conditions of a SELECT prove, given as the `cases` they
    /// can hold in: what all prove, and each case apart in [`Facts::cases`].
    pub(super) fn with_cases(&self, mut cases: Vec<Learned>) -> Facts {
        if cases.len() == 1 {
            return self.with(cases.remove(0));
        }
        let mut facts = self.with(merge(cases.clone()));
        facts.cases = Rc::new(cases);
        facts
    }

    /// Whether these facts limit the values of a column.
    pub(super) fn limits_values(&self) -> bool {
        !self.values.is_empty()
    }

    /// These facts in each way the conditions in force can hold, when there are several.
    pub(super) fn cases(&self) -> impl Iterator<Item = Facts> + '_ {
        self.cases.iter().map(|case| {
            let mut facts = self.with(case.clone());
            facts.cases = Rc::default();
            facts
        })
    }
}

/// The conditions every row of a SELECT satisfies: WHERE, HAVING, and the ON of inner
/// joins. An ON that an outer join null-extends does not count: it is satisfied by the
/// rows that are there, and the extended ones are not. That is the right side of a
/// `LEFT` or `FULL` join, and everything left of a `RIGHT` or `FULL` one.
pub(super) fn conditions(select: &Select) -> Vec<&Expr> {
    fn extends_left(join: &Join) -> bool {
        matches!(
            join.join_operator,
            JoinOperator::Right(_) | JoinOperator::RightOuter(_) | JoinOperator::FullOuter(_)
        )
    }
    fn extends_right(join: &Join) -> bool {
        matches!(
            join.join_operator,
            JoinOperator::Left(_)
                | JoinOperator::LeftOuter(_)
                | JoinOperator::FullOuter(_)
                | JoinOperator::OuterApply
        )
    }
    fn group<'s>(factor: &'s TableFactor, into: &mut Vec<&'s Expr>) {
        if let TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } = factor
        {
            chain(table_with_joins, into);
        }
    }
    fn chain<'s>(table: &'s TableWithJoins, into: &mut Vec<&'s Expr>) {
        // `later[k]`: whether a join after the k-th relation null-extends it.
        let mut later = vec![false; table.joins.len() + 1];
        for (k, join) in table.joins.iter().enumerate() {
            if extends_left(join) {
                later[..=k].iter_mut().for_each(|extended| *extended = true);
            }
        }
        if !later[0] {
            group(&table.relation, into);
        }
        for (k, join) in table.joins.iter().enumerate() {
            if later[k + 1] || extends_right(join) {
                continue;
            }
            group(&join.relation, into);
            if let JoinOperator::Join(JoinConstraint::On(on))
            | JoinOperator::Inner(JoinConstraint::On(on)) = &join.join_operator
            {
                into.push(on);
            }
        }
    }
    let mut found = Vec::new();
    for table in &select.from {
        chain(table, &mut found);
    }
    found.extend(select.selection.iter());
    found.extend(select.having.iter());
    found
}

impl<'a> Analyzer<'a> {
    /// The facts in force inside `select`, once its conditions are applied.
    pub(super) fn narrow_select(&self, select: &Select, scope: &Scope, facts: &Facts) -> Facts {
        let mut cases = vec![Learned::default()];
        for cond in conditions(select) {
            cases = both(cases, self.learn_cases(cond, true, scope));
        }
        if !cases.iter().any(Learned::limits_values) && !facts.limits_values() {
            return facts.with_cases(cases);
        }
        // What all cases prove makes an outer join's row present, so its `CHECK`s hold.
        let proven = facts.with(merge(cases.clone()));
        facts.with_cases(self.checked(cases, scope, &proven))
    }

    /// `cases` combined with the `CHECK`s of the tables of `scope`, which hold for every row:
    /// under `kind = 'card'`, only the `kind = 'card'` arm of a `CHECK` is left. Only where
    /// a case limits the values of a column, which is what tells the arms apart.
    pub(super) fn checked(
        &self,
        mut cases: Vec<Learned>,
        scope: &Scope,
        facts: &Facts,
    ) -> Vec<Learned> {
        if cases.iter().any(Learned::limits_values) || facts.limits_values() {
            for check in self.checks_in(scope, facts) {
                cases = both(cases, self.learn_cases(&check, true, scope));
            }
        }
        cases
    }

    /// The `CHECK` conditions of the schema tables of `scope`, with their columns qualified
    /// by the source's reference, that are true for each row they read: a `CHECK` passes a
    /// row it is NULL for, and an outer join's NULL row passes none.
    fn checks_in(&self, scope: &Scope, facts: &Facts) -> Vec<Expr> {
        let mut found = Vec::new();
        let named = scope
            .iter()
            .filter_map(|source| Some((source, source.table.named()?)));
        for (source, table) in named {
            if source.reference.is_empty()
                || facts.is_null_extended(&source.reference)
                || self.virtual_columns(table).is_some()
            {
                continue;
            }
            for check in self.schema.checks(table) {
                let mut check = check.clone();
                let _ = visit_expressions_mut(&mut check, |expr| {
                    if let Expr::Identifier(ident) = expr {
                        let qualifier = Ident::with_quote('"', source.reference.clone());
                        let renamed = source.renames.as_ref().and_then(|renames| {
                            let rename = renames.of(&folded(ident, self.dialect))?;
                            Some(Ident::with_quote('"', rename.alias.clone()))
                        });
                        let column = renamed.unwrap_or_else(|| ident.clone());
                        *expr = Expr::CompoundIdentifier(vec![qualifier, column]);
                    }
                    ControlFlow::<()>::Continue(())
                });
                if self.nullability(&check, scope, facts) == Nullability::NonNull {
                    found.push(check);
                }
            }
        }
        found
    }

    /// What is proven not NULL when `cond` evaluates to `truth`, whichever way it does.
    pub(super) fn learn(&self, cond: &Expr, truth: bool, scope: &Scope) -> Learned {
        merge(self.learn_cases(cond, truth, scope))
    }

    /// What is proven not NULL when `cond` evaluates to `truth`, for each way it can: the
    /// sides of an `OR` that holds, of an `AND` that fails.
    #[recursive::recursive]
    pub(super) fn learn_cases(&self, cond: &Expr, truth: bool, scope: &Scope) -> Vec<Learned> {
        use BinaryOperator::*;
        match cond {
            Expr::Nested(inner) => self.learn_cases(inner, truth, scope),
            Expr::UnaryOp {
                op: UnaryOperator::Not,
                expr,
            } => self.learn_cases(expr, !truth, scope),
            Expr::BinaryOp {
                left,
                op: op @ (And | Or),
                right,
            } => {
                let (l, r) = (
                    self.learn_cases(left, truth, scope),
                    self.learn_cases(right, truth, scope),
                );
                if (*op == And) == truth {
                    both(l, r)
                } else {
                    either(l, r)
                }
            }
            Expr::IsTrue(inner) if truth => self.learn_cases(inner, true, scope),
            Expr::IsFalse(inner) if truth => self.learn_cases(inner, false, scope),
            Expr::IsNotTrue(inner) if !truth => self.learn_cases(inner, true, scope),
            Expr::IsNotFalse(inner) if !truth => self.learn_cases(inner, false, scope),
            _ => vec![self.learn_one(cond, truth, scope)],
        }
    }

    /// [`Self::learn`] of a condition that is no `AND`, `OR` or `NOT`.
    fn learn_one(&self, cond: &Expr, truth: bool, scope: &Scope) -> Learned {
        use BinaryOperator::*;
        match cond {
            Expr::IsNull(inner) if !truth => self.proven(inner, scope),
            Expr::IsNotNull(inner) if truth => self.proven(inner, scope),
            Expr::IsNull(inner) | Expr::IsNotNull(inner)
                if matches!(**inner, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) =>
            {
                let mut learned = Learned::default();
                if let Some((reference, _, column)) = self.locate_column(inner, scope) {
                    learned.null.insert((reference, column));
                }
                learned
            }
            // `x IS NOT NULL` false, `x IS NULL` true and the like say nothing about `x`.
            Expr::IsNull(_)
            | Expr::IsNotNull(_)
            | Expr::IsTrue(_)
            | Expr::IsFalse(_)
            | Expr::IsNotTrue(_)
            | Expr::IsNotFalse(_) => Learned::default(),
            // An empty subquery or array makes `x IN (...)` false and `x NOT IN (...)` true
            // for a NULL `x`: only `x IN (...)` being true proves `x` is there.
            Expr::In {
                expr: inner,
                target: InTarget::Subquery(_),
                negated,
                ..
            }
            | Expr::In {
                expr: inner,
                target: InTarget::Unnest(_) | InTarget::Table { .. },
                negated,
                ..
            } => {
                if truth != *negated {
                    self.proven(inner, scope)
                } else {
                    Learned::default()
                }
            }
            Expr::AnyOp { left, .. } => {
                if truth {
                    self.proven(left, scope)
                } else {
                    Learned::default()
                }
            }
            Expr::BinaryOp {
                left,
                op: Eq,
                right,
            } if truth => {
                let mut learned = self.proven(cond, scope);
                learned
                    .values
                    .extend(self.column_values(left, &[right.as_ref()], scope));
                learned
                    .values
                    .extend(self.column_values(right, &[left.as_ref()], scope));
                learned
            }
            Expr::In {
                expr: inner,
                target: InTarget::List(list),
                negated: false,
                ..
            } if truth => {
                let mut learned = self.proven(cond, scope);
                let list: Vec<&Expr> = list.iter().collect();
                learned
                    .values
                    .extend(self.column_values(inner, &list, scope));
                learned
            }
            Expr::In {
                expr: inner,
                target: InTarget::List(list),
                negated: true,
                ..
            } if truth => {
                let mut learned = self.proven(cond, scope);
                let list: Vec<&Expr> = list.iter().collect();
                learned
                    .values
                    .extend(self.values_besides(inner, &list, scope));
                learned
            }
            Expr::BinaryOp {
                left,
                op: NotEq,
                right,
            } if truth => {
                let mut learned = self.proven(cond, scope);
                learned
                    .values
                    .extend(self.values_besides(left, &[right.as_ref()], scope));
                learned
                    .values
                    .extend(self.values_besides(right, &[left.as_ref()], scope));
                learned
            }
            // `x IS DISTINCT FROM NULL` is `x IS NOT NULL`; against anything else, `x` may
            // be NULL whether it holds or not.
            Expr::IsDistinctFrom(left, right) | Expr::IsNotDistinctFrom(left, right)
                if truth == matches!(cond, Expr::IsDistinctFrom(..)) =>
            {
                match (is_null_literal(left), is_null_literal(right)) {
                    (false, true) => self.proven(left, scope),
                    (true, false) => self.proven(right, scope),
                    _ => Learned::default(),
                }
            }
            Expr::AllOp { .. } | Expr::IsNotDistinctFrom(..) | Expr::IsDistinctFrom(..) => {
                Learned::default()
            }
            Expr::Exists { subquery, negated } if truth != *negated => {
                self.learn_exists(subquery, scope)
            }
            Expr::Exists { .. } => Learned::default(),
            // A condition that is true, or false, is not NULL, and neither are the operands
            // whose NULL would have made it NULL.
            other => self.proven(other, scope),
        }
    }

    /// What a `CASE` branch after `cond` learns where `cond` did not hold: the column of
    /// `column = constant` or `column IN (constants)` keeps its other values, whether
    /// `cond` was false or NULL.
    pub(super) fn learn_skipped(&self, cond: &Expr, scope: &Scope) -> Learned {
        let (column, constants): (&Expr, Vec<&Expr>) = match cond {
            Expr::Nested(inner) => return self.learn_skipped(inner, scope),
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } if matches!(**left, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) => {
                (left, vec![right])
            }
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } => (right, vec![left]),
            Expr::In {
                expr,
                target: InTarget::List(list),
                negated: false,
                ..
            } => (expr, list.iter().collect()),
            _ => return Learned::default(),
        };
        Learned {
            values: self.values_besides(column, &constants, scope),
            ..Learned::default()
        }
    }

    /// The values a column of known values keeps besides `constants`: where `column <>
    /// constant` or `column NOT IN (constants)` holds, or `column = constant` does not.
    fn values_besides(
        &self,
        column: &Expr,
        constants: &[&Expr],
        scope: &Scope,
    ) -> Vec<ColumnValues> {
        let known = self
            .resolve_column(column, scope)
            .and_then(|typed| typed.values);
        let (Some((reference, name, excluded)), Some(known)) =
            (self.column_values(column, constants, scope), known)
        else {
            return Vec::new();
        };
        let kept = crate::values::difference(&known, &excluded);
        vec![(reference, name, kept)]
    }

    /// Records `unmatched-literal` for each term of the `AND` of `selection`, a `WHERE`,
    /// that compares a column of known values with constants it never holds:
    /// `column = constant` or `column IN (constants)`.
    pub(super) fn check_unmatched(&self, selection: &Expr, scope: &Scope) {
        if !self.diag.enabled() || !self.judges_names() {
            return;
        }
        for term in super::fanout::conjuncts(selection) {
            let (column, constants): (&Expr, Vec<&Expr>) = match term {
                Expr::BinaryOp {
                    left,
                    op: BinaryOperator::Eq,
                    right,
                } if crate::values::constant(right).is_some() => (left, vec![right]),
                Expr::BinaryOp {
                    left,
                    op: BinaryOperator::Eq,
                    right,
                } => (right, vec![left]),
                Expr::In {
                    expr,
                    target: InTarget::List(list),
                    negated: false,
                    ..
                } => (expr, list.iter().collect()),
                _ => continue,
            };
            let known = self
                .resolve_column(column, scope)
                .and_then(|typed| typed.values);
            let (Some((reference, name, constants)), Some(known)) =
                (self.column_values(column, &constants, scope), known)
            else {
                continue;
            };
            if crate::values::excludes(&known, &constants) {
                self.diag.record(
                    Rule::UnmatchedLiteral,
                    format!(
                        "`{reference}.{name}` is never {}, so this WHERE matches no row",
                        crate::values::spell(&constants, "or")
                    ),
                );
            }
        }
    }

    /// `column = constant` or `column IN (constants)`: the values the column keeps. Only
    /// where comparison is exact: MySQL compares with case-insensitive collations by
    /// default, and a `citext` column ignores case.
    fn column_values(
        &self,
        column: &Expr,
        constants: &[&Expr],
        scope: &Scope,
    ) -> Option<ColumnValues> {
        if !matches!(self.dialect, SqlDialect::Postgres | SqlDialect::Sqlite)
            || !matches!(column, Expr::Identifier(_) | Expr::CompoundIdentifier(_))
        {
            return None;
        }
        let values = constants
            .iter()
            .map(|expr| crate::values::constant(expr))
            .collect::<Option<Vec<_>>>()?;
        let (reference, _, name) = self.locate_column(column, scope)?;
        let typed = self.resolve_column(column, scope)?;
        if typed
            .sql()
            .is_some_and(|sql| sql.eq_ignore_ascii_case("CITEXT"))
        {
            return None;
        }
        // `status = '1'` compares as `status = 1`: a constant of another kind is not a value.
        let kind = super::literals::python_kind(&typed);
        let same = |value: &Value| match value {
            Value::Str(_) => kind == Some("str"),
            Value::Int(_) => kind == Some("int"),
        };
        if !values.iter().all(same) {
            return None;
        }
        let values = match typed.values.as_deref() {
            Some(known) => self.as_compared(typed.sql(), known, values),
            None => values,
        };
        Some((reference, name, values))
    }

    /// `constants` as a column of `sql_type` and the values `known` compares them: a
    /// PostgreSQL `CHAR(n)` ignores trailing spaces.
    pub(super) fn as_compared(
        &self,
        sql_type: Option<&str>,
        known: &[Value],
        constants: Vec<Value>,
    ) -> Vec<Value> {
        if self.dialect == SqlDialect::Postgres
            && sql_type.is_some_and(|sql| super::operators::type_base(sql) == "CHAR")
        {
            crate::values::unpadded(known, constants)
        } else {
            constants
        }
    }

    /// What is proven not NULL where `cond` is not true: false, or NULL. Only a condition
    /// that cannot be NULL tells anything, as a row that fails `a > 5` may hold a NULL `a`.
    pub(super) fn learn_not_true(&self, cond: &Expr, scope: &Scope, facts: &Facts) -> Learned {
        if self.nullability(cond, scope, facts) == Nullability::NonNull {
            self.learn(cond, false, scope)
        } else {
            Learned::default()
        }
    }

    /// What a correlated `EXISTS (SELECT ... WHERE cond)` that holds proves about the
    /// relations of `scope`: what `cond` proves about them, as some row satisfied it.
    fn learn_exists(&self, query: &Query, scope: &Scope) -> Learned {
        let SetExpr::Select(select) = query.body.as_ref() else {
            return Learned::default();
        };
        let Some(selection) = select
            .selection
            .as_ref()
            .filter(|_| rows_pass_where(select, self.dialect))
        else {
            return Learned::default();
        };
        let Ok((inner, sources)) = self.correlated(scope).scope_of(&select.from);
        let outer = |reference: &String| !sources.reads(reference) && scope.reads(reference);
        let learned = inner.learn(selection, true, &sources);
        Learned {
            columns: learned
                .columns
                .into_iter()
                .filter(|(r, _)| outer(r))
                .collect(),
            present: learned.present.into_iter().filter(|r| outer(r)).collect(),
            exprs: FxHashSet::default(),
            values: learned
                .values
                .into_iter()
                .filter(|(r, _, _)| outer(r))
                .collect(),
            null: learned.null.into_iter().filter(|(r, _)| outer(r)).collect(),
        }
    }

    /// Whether this call is NULL for a NULL argument, as far as narrowing goes: the rule
    /// that types it makes it NULL when an argument is, and it is no always valued aggregate.
    fn is_strict_call(&self, name: &str, args: &[&Expr], scope: &Scope) -> bool {
        matches!(
            self.function_rule(name, args, scope),
            Ok(Some((rule, _))) if matches!(
                rule.nullability,
                FunctionNullability::Strict | FunctionNullability::Aggregate
            )
        ) && lookup(name).is_none_or(|info| info.behavior != Behavior::AlwaysValued)
    }

    /// What is not NULL when `expr` is not NULL.
    #[recursive::recursive]
    fn proven(&self, expr: &Expr, scope: &Scope) -> Learned {
        use BinaryOperator::*;
        let mut learned = Learned::default();
        match expr {
            Expr::Nested(inner) | Expr::Collate { expr: inner, .. } => {
                return self.proven(inner, scope)
            }
            Expr::Cast {
                expr: inner, kind, ..
            } if !matches!(
                kind,
                sqlparser::ast::CastKind::TryCast | sqlparser::ast::CastKind::SafeCast
            ) =>
            {
                return self.proven(inner, scope)
            }
            Expr::UnaryOp { expr: inner, .. } => return self.proven(inner, scope),
            // A literal's nullability is fixed; a placeholder reads as `NULL` here, and
            // `WHERE id = %(id)s` must not make every `NULL` in the query non-null.
            Expr::Value(_) => return learned,
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => {
                if let Some((reference, _, column)) = self.locate_column(expr, scope) {
                    learned.present.insert(reference.clone());
                    learned.columns.insert((reference, column));
                } else if let (Some(_), Expr::Identifier(ident)) =
                    (self.whole_row_table(expr, scope), expr)
                {
                    // A null-extended row is NULL as a whole; a matched one is not.
                    learned.present.insert(fold(ident, self.dialect));
                }
                return learned;
            }
            Expr::BinaryOp { left, op, right } => match op {
                And | Or | Xor | Spaceship => return learned,
                _ => {
                    learned.exprs.insert(ExprKey::of(expr));
                    return self
                        .proven(left, scope)
                        .union(self.proven(right, scope))
                        .union(learned);
                }
            },
            Expr::In {
                expr: inner,
                target: InTarget::List(_),
                ..
            } => return self.proven(inner, scope),
            // Over an empty set they are false or true, not NULL, whatever the left side is.
            Expr::In {
                target: InTarget::Subquery(_) | InTarget::Unnest(_) | InTarget::Table { .. },
                ..
            }
            | Expr::AnyOp { .. } => return learned,
            Expr::Between {
                expr: inner,
                low,
                high,
                ..
            } => {
                return self
                    .proven(inner, scope)
                    .union(self.proven(low, scope))
                    .union(self.proven(high, scope))
            }
            Expr::Like {
                expr: inner,
                pattern,
                ..
            }
            | Expr::ILike {
                expr: inner,
                pattern,
                ..
            }
            | Expr::SimilarTo {
                expr: inner,
                pattern,
                ..
            }
            | Expr::RLike {
                expr: inner,
                pattern,
                ..
            } => return self.proven(inner, scope).union(self.proven(pattern, scope)),
            Expr::Function(func) => {
                learned.exprs.insert(ExprKey::of(expr));
                let args = positional_args(&func.args);
                if func.over.is_none() && self.is_strict_call(&function_name(func), &args, scope) {
                    for arg in args {
                        learned = learned.union(self.proven(arg, scope));
                    }
                }
                return learned;
            }
            _ => {}
        }
        learned.exprs.insert(ExprKey::of(expr));
        learned
    }
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use crate::analyzer::{analyze_select, load_schema};

    const SCHEMA: &str =
        "CREATE TABLE t (id INTEGER PRIMARY KEY, a INTEGER, b INTEGER, c TEXT, doc JSONB NOT NULL);
        CREATE TABLE u (id INTEGER PRIMARY KEY, t_id INTEGER NOT NULL, n INTEGER);";

    /// One mark per result column: `N` nullable, `-` non-null, `?` unknown.
    fn marks(sql: &str) -> String {
        let schema = Some(load_schema(SCHEMA, "postgres"));
        analyze_select(sql, "postgres", schema.as_deref())
            .unwrap()
            .iter()
            .map(|col| match col.nullability {
                Nullability::Nullable => 'N',
                Nullability::NonNull => '-',
                Nullability::Unknown => '?',
            })
            .collect()
    }

    #[test]
    fn test_where_narrows_columns() {
        assert_eq!(marks("SELECT a, b FROM t"), "NN");
        assert_eq!(marks("SELECT a, b FROM t WHERE a IS NOT NULL"), "-N");
        assert_eq!(marks("SELECT a, b FROM t WHERE a = 1"), "-N");
        assert_eq!(marks("SELECT a, b FROM t WHERE 1 < a"), "-N");
        assert_eq!(marks("SELECT a, b FROM t WHERE a = b"), "--");
        assert_eq!(marks("SELECT a, b FROM t WHERE a IN (1, 2)"), "-N");
        assert_eq!(marks("SELECT a, b FROM t WHERE a BETWEEN 1 AND 2"), "-N");
        assert_eq!(marks("SELECT a, c FROM t WHERE c LIKE 'x%'"), "N-");
        assert_eq!(
            marks("SELECT a, b FROM t WHERE a > 1 AND b IS NOT NULL"),
            "--"
        );
        assert_eq!(marks("SELECT a, b FROM t WHERE NOT (a IS NULL)"), "-N");
        assert_eq!(marks("SELECT a FROM t WHERE (a IS NOT NULL)"), "-");
        assert_eq!(marks("SELECT a, b FROM t WHERE a IS TRUE"), "-N");
        assert_eq!(marks("SELECT a, b FROM t WHERE a > 1 IS TRUE"), "-N");
        assert_eq!(marks("SELECT * FROM t WHERE a IS NOT NULL"), "--NN-");
    }

    #[test]
    fn test_conditions_that_prove_nothing() {
        assert_eq!(marks("SELECT a FROM t WHERE a IS NULL"), "N");
        assert_eq!(marks("SELECT a FROM t WHERE a IS NOT DISTINCT FROM 1"), "N");
        assert_eq!(marks("SELECT a FROM t WHERE a IS NOT TRUE"), "N");
        assert_eq!(marks("SELECT a FROM t WHERE NOT (a > 1)"), "-");
        assert_eq!(marks("SELECT a FROM t WHERE a = ALL (ARRAY[1])"), "N");
        assert_eq!(marks("SELECT a FROM t WHERE a > 1 OR b > 1"), "N");
        assert_eq!(marks("SELECT a FROM t WHERE a > 1 OR a IS NOT NULL"), "-");
        assert_eq!(marks("SELECT a, b FROM t WHERE COALESCE(a, b) > 1"), "NN");
        assert_eq!(
            marks("SELECT a FROM t WHERE a IS NULL OR a > 1 AND false"),
            "N"
        );
    }

    #[test]
    fn test_narrowing_through_expressions() {
        assert_eq!(marks("SELECT a, b FROM t WHERE a + 1 > 1"), "-N");
        assert_eq!(marks("SELECT a, c FROM t WHERE lower(c) = 'x'"), "N-");
        assert_eq!(marks("SELECT a FROM t WHERE a::BIGINT = 1"), "-");
        assert_eq!(
            marks("SELECT lower(c) FROM t WHERE lower(c) IS NOT NULL"),
            "-"
        );
        // lower(c) is only NULL for a NULL c, so upper(c) is not NULL either.
        assert_eq!(
            marks("SELECT lower(c), upper(c), c FROM t WHERE lower(c) IS NOT NULL"),
            "---"
        );
    }

    #[test]
    fn test_json_key_test_does_not_narrow_the_accessor() {
        // `doc ? 'k'` is also true for an array holding the string 'k', where `doc -> 'k'`
        // is NULL.
        assert_eq!(
            marks("SELECT doc -> 'k', doc ->> 'k', doc -> 'j' FROM t WHERE doc ? 'k'"),
            "NNN"
        );
        // A JSON `null` passes `IS NOT NULL`, and psycopg loads it as `None`; its text does
        // not.
        assert_eq!(
            marks("SELECT doc -> 'k', doc ->> 'k' FROM t WHERE doc -> 'k' IS NOT NULL AND doc ->> 'k' IS NOT NULL"),
            "N-"
        );
        assert_eq!(marks("SELECT doc -> 'k' FROM t WHERE NOT doc ? 'k'"), "N");
    }

    #[test]
    fn test_right_side_of_and_and_or() {
        assert_eq!(
            marks("SELECT a IS NOT NULL AND a > 1, a > 1 AND a IS NOT NULL, a IS NULL OR a > 1 FROM t"),
            "-N-"
        );
        assert_eq!(
            marks("SELECT a > 1 AND b > 1, a IS NULL AND b > 1 FROM t"),
            "NN"
        );
    }

    #[test]
    fn test_case_branches_see_their_condition() {
        assert_eq!(
            marks("SELECT CASE WHEN a IS NOT NULL THEN a ELSE 0 END, CASE WHEN a IS NULL THEN 0 ELSE a END FROM t"),
            "--"
        );
        assert_eq!(
            marks("SELECT CASE WHEN a IS NULL THEN a ELSE 0 END, CASE WHEN a > 1 THEN a ELSE 0 END FROM t"),
            "N-"
        );
        assert_eq!(
            marks("SELECT CASE a WHEN 1 THEN a ELSE 0 END, CASE WHEN a IS NULL THEN 1 WHEN b IS NULL THEN 2 ELSE a + b END FROM t"),
            "--"
        );
        assert_eq!(marks("SELECT CASE WHEN a IS NULL THEN 1 END FROM t"), "N");
    }

    #[test]
    fn test_inner_join_conditions_narrow() {
        // A condition on a column of an outer-joined relation drops the extended rows.
        assert_eq!(
            marks(
                "SELECT t.id, u.id, u.n FROM t LEFT JOIN u ON u.t_id = t.id WHERE u.id IS NOT NULL"
            ),
            "--N"
        );
        assert_eq!(
            marks("SELECT t.id, u.id FROM t LEFT JOIN u ON u.t_id = t.id WHERE u.n > 1"),
            "--"
        );
        assert_eq!(
            marks("SELECT t.id, u.id FROM t LEFT JOIN u ON u.t_id = t.id WHERE u.id IS NULL"),
            "-N"
        );
        assert_eq!(
            marks(
                "SELECT t.id, u.id FROM t LEFT JOIN u ON u.t_id = t.id WHERE t.id = 1 OR u.id = 1"
            ),
            "-N"
        );
        assert_eq!(
            marks("SELECT t.id, u.id FROM t RIGHT JOIN u ON u.t_id = t.id WHERE t.id = 1"),
            "--"
        );
        assert_eq!(
            marks("SELECT t.id, u.id FROM t FULL JOIN u ON u.t_id = t.id WHERE t.id = 1"),
            "-N"
        );
        // The ON of an outer join filters nothing on the preserved side.
        assert_eq!(
            marks("SELECT t.id, u.id FROM t LEFT JOIN u ON u.t_id = t.id AND u.n IS NOT NULL"),
            "-N"
        );
        // The ON of an inner join joined later narrows an earlier outer join.
        assert_eq!(
            marks("SELECT t.id, u.id, v.id FROM t LEFT JOIN u ON u.t_id = t.id JOIN t v ON v.id = u.n"),
            "---"
        );
        assert_eq!(
            marks("SELECT t.id, u.id FROM t LEFT JOIN u ON u.t_id = t.id WHERE u.id IS NOT NULL AND u.n IS NULL"),
            "--"
        );
        // An inner join's ON holds for the rows of its own side only: a RIGHT JOIN after
        // it null-extends them, and a LEFT JOIN before it null-extends the group.
        assert_eq!(
            marks("SELECT t.id, u.id, v.id FROM t JOIN u ON u.t_id = t.id RIGHT JOIN t v ON v.id = u.n"),
            "NN-"
        );
        assert_eq!(
            marks("SELECT t.id, u.id, v.id FROM t LEFT JOIN (u JOIN t v ON v.id = u.n) ON u.t_id = t.id"),
            "-NN"
        );
        assert_eq!(
            marks(
                "SELECT t.id, u.id, v.id FROM t JOIN (u JOIN t v ON v.id = u.n) ON u.t_id = t.id"
            ),
            "---"
        );
    }

    #[test]
    fn test_narrowing_stays_inside_the_select() {
        // The outer WHERE does not reach into a derived table or a CTE.
        assert_eq!(
            marks("SELECT d.a FROM (SELECT a FROM t) d WHERE d.a IS NOT NULL"),
            "-"
        );
        assert_eq!(
            marks("SELECT a, (SELECT a FROM t t2 WHERE t2.id = t.id) FROM t WHERE a IS NOT NULL"),
            "-N"
        );
        assert_eq!(
            marks("SELECT a, (SELECT max(a) FROM t t2) FROM t WHERE a IS NOT NULL"),
            "-N"
        );
        // A correlated subquery reads the outer row's facts.
        assert_eq!(
            marks("SELECT (SELECT t.a) FROM t WHERE t.a IS NOT NULL"),
            "-"
        );
        assert_eq!(marks("SELECT (SELECT t.a) FROM t"), "N");
    }

    #[test]
    fn test_having_narrows_groups() {
        assert_eq!(
            marks("SELECT a, max(b) FROM t GROUP BY a HAVING a IS NOT NULL AND max(b) IS NOT NULL"),
            "--"
        );
    }
}
