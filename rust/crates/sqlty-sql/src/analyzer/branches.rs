use std::borrow::Cow;

use sqlparser::ast::{BinaryOperator, Expr};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::facts::{Facts, Learned};
use super::inference::Guard;
use super::sources::Scope;
use super::type_algebra::{common_of, strip};
use super::typed::Typed;
use super::Inferred;
use crate::column::{any_nullable, Nulls};

enum Test<'e> {
    Holds(&'e Expr),
    Equals(&'e Expr, &'e Expr),
    Present(&'e Expr),
}

impl<'e> Test<'e> {
    fn condition(&self) -> Cow<'e, Expr> {
        match *self {
            Test::Holds(condition) => Cow::Borrowed(condition),
            Test::Equals(operand, value) => Cow::Owned(Expr::BinaryOp {
                left: Box::new(operand.clone()),
                op: BinaryOperator::Eq,
                right: Box::new(value.clone()),
            }),
            Test::Present(value) => Cow::Owned(Expr::IsNotNull(Box::new(value.clone()))),
        }
    }
}

impl Guard {
    fn test(self, tested: &Expr) -> Test<'_> {
        match self {
            Guard::Holds => Test::Holds(tested),
            Guard::Present => Test::Present(tested),
        }
    }
}

pub(super) struct Branches<'e> {
    arms: Vec<(Test<'e>, &'e Expr)>,
    otherwise: Option<&'e Expr>,
}

impl<'e> Branches<'e> {
    pub(super) fn of_case(case: &'e Expr) -> Option<Self> {
        let Expr::Case {
            operand,
            conditions,
            else_result,
            ..
        } = case
        else {
            return None;
        };
        let test = |condition| match operand {
            Some(operand) => Test::Equals(operand, condition),
            None => Test::Holds(condition),
        };
        let arms = { conditions.iter() }
            .map(|when| (test(&when.condition), &when.result))
            .collect();
        let otherwise = else_result.as_deref();
        Some(Branches { arms, otherwise })
    }

    pub(super) fn results(&self) -> impl Iterator<Item = &'e Expr> + '_ {
        { self.arms.iter() }
            .map(|(_, result)| *result)
            .chain(self.otherwise)
    }

    pub(super) fn of_call(guard: Guard, args: &[&'e Expr]) -> Self {
        let mut arms = Vec::new();
        let mut otherwise = None;
        for pair in args.chunks(2) {
            match *pair {
                [tested, result] => arms.push((guard.test(tested), result)),
                _ => otherwise = pair.first().copied(),
            }
        }
        Branches { arms, otherwise }
    }
}

impl Analyzer<'_> {
    pub(super) fn branches_typed(
        &self,
        what: &str,
        branches: &Branches<'_>,
        scope: &Scope,
    ) -> Inferred<Typed> {
        let mut results = Vec::with_capacity(branches.arms.len() + 1);
        let mut skipped = self.clone();
        for (test, result) in &branches.arms {
            let condition = test.condition();
            let learned = skipped.learn(&condition, true, scope);
            if learned.limits_values() {
                let mut inner = skipped.clone();
                inner.facts = skipped.facts.with(learned);
                results.push(inner.expr(result, scope)?);
            } else {
                results.push(skipped.expr(result, scope)?);
            }
            let rest = skipped.learn_skipped(&condition, scope);
            if rest.limits_values() {
                skipped.facts = std::mem::take(&mut skipped.facts).and(rest);
            }
        }
        if let Some(expr) = branches.otherwise {
            results.push(skipped.expr(expr, scope)?);
        }
        if matches!(self.dialect, SqlDialect::Postgres(_)) && branches.otherwise.is_some() {
            let mut ordered = results.clone();
            ordered.rotate_right(1);
            let first = common_of(ordered, self.dialect);
            let common = common_of(results.iter().cloned(), self.dialect);
            if let (Some(first), Some(common)) = (first, common) {
                return Ok(match first.sql() == common.sql() {
                    true => common,
                    false => first,
                });
            }
        }
        Ok(self.unified(what, &results))
    }

    pub(super) fn unified(&self, what: &str, types: &[Typed]) -> Typed {
        if let Some(common) = common_of(types.iter().cloned(), self.dialect) {
            return common;
        }
        let mut known = types.iter().filter(|typed| typed.is_known());
        match (self.reject_unmatched(what, types), known.next()) {
            (false, Some(first)) => strip(first.clone()),
            _ => Typed::UNKNOWN,
        }
    }

    pub(super) fn branches_nulls(
        &self,
        branches: &Branches<'_>,
        scope: &Scope,
        facts: &Facts,
    ) -> Nulls {
        let reached = |branch: &Facts| !branch.contradicts() || facts.contradicts();
        let mut skipped = facts.clone();
        let mut results = Vec::with_capacity(branches.arms.len() + 1);
        for (test, result) in &branches.arms {
            let condition = test.condition();
            {
                let taken = skipped.with(self.learn(&condition, true, scope));
                if reached(&taken) {
                    results.push(self.arm_nulls(result, scope, &taken));
                }
            }
            let unmatched = self.learn_not_true(&condition, scope, &skipped);
            skipped = skipped
                .and(unmatched)
                .and(self.learn_skipped(&condition, scope));
        }
        if reached(&skipped) {
            let otherwise = { branches.otherwise }.map_or(Nulls::NULLABLE, |expr| {
                self.arm_nulls(expr, scope, &skipped)
            });
            results.push(otherwise);
        }
        any_nullable(results)
    }

    fn arm_nulls(&self, result: &Expr, scope: &Scope, facts: &Facts) -> Nulls {
        let nullability = self.nullability(result, scope, facts);
        if nullability.is_non_null() {
            return nullability;
        }
        let checked = self.checked(vec![Learned::default()], scope, facts);
        if checked.len() < 2 {
            return nullability;
        }
        let arms = checked
            .into_iter()
            .map(|arm| facts.with(arm))
            .filter(|arm| !arm.contradicts());
        let mut arms = arms.peekable();
        if arms.peek().is_some()
            && arms.all(|arm| self.nullability(result, scope, &arm).is_non_null())
        {
            nullability.narrowed()
        } else {
            nullability
        }
    }
}
