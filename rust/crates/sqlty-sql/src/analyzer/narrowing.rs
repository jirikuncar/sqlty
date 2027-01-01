use sqlparser::ast::InTarget;
use std::ops::ControlFlow;

use sqlparser::ast::{
    visit_expressions_mut, BinaryOperator, Expr, Ident, Join, JoinConstraint, JoinOperator, Query,
    Select, SelectItem, SetExpr, TableFactor, TableWithJoins, UnaryOperator,
};

use super::ast::{row_items, strip};
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::facts::{merge, restrict, restricted, shown, ColumnValues, Facts, Learned};
use super::functions::{function_name, is_aggregate_call, positional_args};
use super::hashing::ExprKey;
use super::inference::{Aggregate, FunctionNullability};
use super::json::is_null_literal;
use super::nullability::rows_pass_where;
use super::sources::Scope;
use super::tenancy::has_window;
use crate::catalog::{fold, folded};
use crate::column::Column;
use crate::diagnostics::NameDiagnostic;
use crate::rule_patterns::{given, judged, shape, Known, UNLISTED};
use crate::values::{Value, ValueSet};
use rustc_hash::FxHashSet;

const MAX_CASES: usize = 32;
const MAX_ARMS: usize = 8;

struct Compared {
    reference: String,
    name: String,
    constants: Vec<Value>,
    known: Option<ValueSet>,
}

impl Compared {
    fn kept(self, equal: bool) -> Option<ColumnValues> {
        let values = match equal {
            true => self.constants,
            false => crate::values::difference(self.known.as_deref()?, &self.constants),
        };
        Some((self.reference, self.name, values))
    }
}

pub(super) fn both(mut left: Vec<Learned>, mut right: Vec<Learned>) -> Vec<Learned> {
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

fn per_value(arm: Learned, split: Vec<ColumnValues>) -> Vec<Learned> {
    split
        .into_iter()
        .fold(vec![arm], |cases, (reference, column, values)| {
            let single = values
                .into_iter()
                .map(|value| Learned {
                    values: restricted([(reference.clone(), column.clone(), vec![value])]),
                    ..Learned::default()
                })
                .collect();
            both(cases, single)
        })
}

pub(super) fn either(mut left: Vec<Learned>, right: Vec<Learned>) -> Vec<Learned> {
    left.extend(right);
    possible(left)
}

fn possible(mut cases: Vec<Learned>) -> Vec<Learned> {
    let given = cases.len();
    if cases.iter().any(|case| !case.contradicts()) {
        cases.retain(|case| !case.contradicts());
    }
    if cases.len() < given {
        for case in &mut cases {
            case.relies_on_checks = true;
        }
    }
    if cases.len() > MAX_CASES {
        return vec![merge(cases)];
    }
    cases
}

pub(super) fn conditions(select: &Select) -> Vec<&Expr> {
    let mut found = inner_conditions(&select.from);
    found.extend(select.selection.iter());
    found.extend(select.having.iter());
    found
}

pub(super) fn inner_conditions(from: &[TableWithJoins]) -> Vec<&Expr> {
    (inner_joins(from).into_iter())
        .filter_map(|constraint| match constraint {
            JoinConstraint::On(on) => Some(on),
            _ => None,
        })
        .collect()
}

pub(super) fn inner_joins(from: &[TableWithJoins]) -> Vec<&JoinConstraint> {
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
    fn group<'s>(factor: &'s TableFactor, into: &mut Vec<&'s JoinConstraint>) {
        if let TableFactor::NestedJoin {
            table_with_joins,
            alias: None,
        } = factor
        {
            chain(table_with_joins, into);
        }
    }
    fn chain<'s>(table: &'s TableWithJoins, into: &mut Vec<&'s JoinConstraint>) {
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
            if let JoinOperator::Join(constraint) | JoinOperator::Inner(constraint) =
                &join.join_operator
            {
                into.push(constraint);
            }
        }
    }
    let mut found = Vec::new();
    for table in from {
        chain(table, &mut found);
    }
    found
}

impl<'a> Analyzer<'a> {
    pub(super) fn narrow_select(&self, select: &Select, scope: &Scope, facts: &Facts) -> Facts {
        let mut cases = vec![Learned::default()];
        for cond in conditions(select) {
            cases = both(cases, self.learn_cases(cond, true, scope));
        }
        if !cases.iter().any(Learned::limits_values) && !facts.limits_values() {
            return facts.with_cases(cases);
        }
        let proven = facts.with(merge(cases.clone()));
        facts.with_cases(self.checked(cases, scope, &proven))
    }

    pub(super) fn select_arms(&self, select: &Select) -> Option<Vec<Vec<Column>>> {
        let projected: Option<Vec<&Expr>> = select
            .projection
            .iter()
            .map(|item| match item {
                SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } => {
                    (!has_window(expr)).then_some(expr)
                }
                _ => None,
            })
            .collect();
        let plain = select.from.len() == 1
            && select.from[0].joins.is_empty()
            && select.distinct.is_none()
            && rows_pass_where(select, self.dialect)
            && matches!(&select.group_by, sqlparser::ast::GroupByExpr::Expressions(by, _) if by.is_empty());
        let projected = projected.filter(|_| plain)?;
        let (mut analyzer, scope) = self.scope_of(&select.from).ok()?;
        if scope
            .iter()
            .filter_map(|source| source.table.named())
            .all(|table| self.schema.checks(table).is_empty())
        {
            return None;
        }
        let base = analyzer.select_facts(select, &scope);
        if base.limits_values() || !base.cases.is_empty() {
            return None;
        }
        let mut arms = vec![Learned::default()];
        for check in self.checks_in(&scope, &base) {
            arms = both(arms, self.learn_cases(&check, true, &scope));
        }
        if arms.len() < 2 || !arms.iter().all(Learned::limits_values) {
            return None;
        }
        let names: Vec<_> = projected
            .iter()
            .filter_map(|expr| match expr {
                Expr::Identifier(ident) => Some(folded(ident, self.dialect)),
                Expr::CompoundIdentifier(idents) => {
                    idents.last().map(|ident| folded(ident, self.dialect))
                }
                _ => None,
            })
            .collect();
        let split = |arm: &Learned| -> Vec<ColumnValues> {
            arm.values
                .iter()
                .flat_map(|(reference, columns)| {
                    columns
                        .iter()
                        .map(move |(column, values)| (reference, column, values))
                })
                .filter(|(_, column, values)| {
                    values.len() > 1 && names.iter().any(|name| name == *column)
                })
                .map(|(reference, column, values)| {
                    (reference.clone(), column.clone(), values.clone())
                })
                .collect()
        };
        let count: usize = arms
            .iter()
            .map(|arm| {
                split(arm)
                    .iter()
                    .map(|(_, _, values)| values.len())
                    .product::<usize>()
            })
            .sum();
        if count > MAX_ARMS {
            return None;
        }
        let keyword = select.select_token.0.span.start;
        let arms: Vec<Facts> = arms
            .into_iter()
            .flat_map(|arm| {
                let columns = split(&arm);
                per_value(arm, columns)
            })
            .map(|arm| base.with(arm))
            .filter(|arm| !arm.contradicts())
            .collect();
        if arms.is_empty() {
            return None;
        }
        arms.into_iter()
            .map(|arm| {
                analyzer.facts = arm;
                analyzer
                    .projection(
                        &select.projection,
                        &scope,
                        Some(&select.from),
                        Some(keyword),
                    )
                    .ok()
            })
            .collect()
    }

    pub(super) fn checked(
        &self,
        mut cases: Vec<Learned>,
        scope: &Scope,
        facts: &Facts,
    ) -> Vec<Learned> {
        if cases.iter().any(Learned::limits_values) || facts.limits_values() {
            for check in self.checks_in(scope, facts) {
                cases = both(cases, self.learn_cases(&check, true, scope));
                for case in &mut cases {
                    case.relies_on_checks = true;
                }
            }
        }
        cases
    }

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
                if self.nullability(&check, scope, facts).is_non_null() {
                    found.push(check);
                }
            }
        }
        found
    }

    pub(super) fn learn(&self, cond: &Expr, truth: bool, scope: &Scope) -> Learned {
        merge(self.learn_cases(cond, truth, scope))
    }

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

    fn learn_one(&self, cond: &Expr, truth: bool, scope: &Scope) -> Learned {
        use BinaryOperator::*;
        match cond {
            Expr::IsNull(inner) if !truth => self.proven(inner, scope),
            Expr::IsNotNull(inner) if truth => self.proven(inner, scope),
            Expr::Between {
                expr,
                negated,
                low,
                high,
            } if truth != *negated => self.proven_all(&[expr, low, high], scope),
            Expr::IsNull(inner) | Expr::IsNotNull(inner)
                if matches!(**inner, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) =>
            {
                let mut learned = Learned::default();
                if let Some((reference, _, column)) = self.locate_column(inner, scope) {
                    learned.null.insert((reference, column));
                }
                learned
            }
            Expr::IsNull(_)
            | Expr::IsNotNull(_)
            | Expr::IsTrue(_)
            | Expr::IsFalse(_)
            | Expr::IsNotTrue(_)
            | Expr::IsNotFalse(_) => Learned::default(),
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
                    (self.proven(inner, scope)).union(self.proven_row(inner, scope))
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
                op: op @ (Eq | NotEq),
                right,
            } if truth => {
                let mut learned = self.proven(cond, scope);
                if *op == Eq {
                    learned = learned.union(self.proven_rows([left, right], scope));
                }
                for (column, constant) in [(left, right), (right, left)] {
                    let constants = std::slice::from_ref(&**constant);
                    let compared = self.compared_values(column, constants, scope);
                    let kept = compared.and_then(|compared| compared.kept(*op == Eq));
                    restrict(&mut learned.values, kept);
                }
                learned
            }
            Expr::In {
                expr: inner,
                target: InTarget::List(list),
                negated,
                ..
            } if truth => {
                let mut learned = self.proven(cond, scope);
                if !negated && list.iter().all(|item| row_items(item).is_some()) {
                    learned = learned.union(self.proven_row(inner, scope));
                }
                let compared = self.compared_values(inner, list, scope);
                let kept = compared.and_then(|compared| compared.kept(!negated));
                restrict(&mut learned.values, kept);
                learned
            }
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
            other => self.proven(other, scope),
        }
    }

    pub(super) fn learn_skipped(&self, cond: &Expr, scope: &Scope) -> Learned {
        if let Expr::Nested(inner) = cond {
            return self.learn_skipped(inner, scope);
        }
        let Some((_, column, constants)) = compared(cond) else {
            return Learned::default();
        };
        let compared = self.compared_values(column, constants, scope);
        Learned {
            values: restricted(compared.and_then(|compared| compared.kept(false))),
            ..Learned::default()
        }
    }

    pub(super) fn check_unmatched(&self, selection: &Expr, scope: &Scope) {
        if !self.diag.enabled() || !self.judges_names() {
            return;
        }
        for term in super::ast::conjuncts(selection) {
            let Some((shape, column, constants)) = compared(term) else {
                continue;
            };
            let Some(compared) = self.compared_values(column, constants, scope) else {
                continue;
            };
            let known = compared.known.as_deref().unwrap_or_default();
            let have = given(
                UNLISTED,
                crate::values::excludes(known, &compared.constants),
            );
            let named = || [format!("{}.{}", shown(&compared.reference), compared.name)];
            let given = |_, text: &mut String| {
                text.push_str(&crate::values::spell(&compared.constants, "or"));
            };
            if let Some(found) = judged(shape, have, named, &given) {
                self.diag.push(NameDiagnostic::matched(found));
            }
        }
    }

    fn compared_values(
        &self,
        column: &Expr,
        constants: &[Expr],
        scope: &Scope,
    ) -> Option<Compared> {
        if !matches!(self.dialect, SqlDialect::Postgres(_) | SqlDialect::Sqlite)
            || !matches!(column, Expr::Identifier(_) | Expr::CompoundIdentifier(_))
        {
            return None;
        }
        let values = constants
            .iter()
            .map(crate::values::constant)
            .collect::<Option<Vec<_>>>()?;
        let resolved = self.resolve_reference(column, scope)?;
        if (resolved.merged.as_ref()).is_some_and(|(_, merged)| merged.typed.is_some()) {
            return None;
        }
        let typed = resolved.found.typed(self.dialect);
        if typed
            .sql()
            .is_some_and(|sql| sql.eq_ignore_ascii_case("CITEXT"))
        {
            return None;
        }
        let kind = super::type_algebra::python_kind(&typed);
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
        Some(Compared {
            reference: resolved.reference.into_owned(),
            name: resolved.column.into_owned(),
            constants: values,
            known: typed.values,
        })
    }

    pub(super) fn as_compared(
        &self,
        sql_type: Option<&str>,
        known: &[Value],
        constants: Vec<Value>,
    ) -> Vec<Value> {
        if matches!(self.dialect, SqlDialect::Postgres(_))
            && sql_type.is_some_and(|sql| super::sql_type::type_base(sql) == "CHAR")
        {
            crate::values::unpadded(known, constants)
        } else {
            constants
        }
    }

    pub(super) fn learn_not_true(&self, cond: &Expr, scope: &Scope, facts: &Facts) -> Learned {
        if self.nullability(cond, scope, facts).is_non_null() {
            self.learn(cond, false, scope)
        } else {
            Learned::default()
        }
    }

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
            any: (learned.any.into_iter())
                .filter(|any| any.iter().all(|(r, _)| outer(r)))
                .collect(),
            values: learned
                .values
                .into_iter()
                .filter(|(r, _)| outer(r))
                .collect(),
            null: learned.null.into_iter().filter(|(r, _)| outer(r)).collect(),
            relies_on_checks: learned.relies_on_checks,
        }
    }

    fn is_strict_call(&self, name: &str, args: &[&Expr], scope: &Scope) -> bool {
        matches!(
            self.function_rule(name, args, scope),
            Ok(Some((rule, _))) if matches!(
                rule.nullability,
                FunctionNullability::Strict
                    | FunctionNullability::Aggregate(Aggregate::Values | Aggregate::Nullable)
            )
        )
    }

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
            Expr::Value(_) => return learned,
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => {
                if let Some(any) = self.merged_key(expr, scope) {
                    if let [(reference, _)] = any.as_slice() {
                        learned.present.insert(reference.clone());
                    }
                    learned.any.insert(any);
                    return learned;
                }
                if let Some((reference, _, column)) = self.locate_column(expr, scope) {
                    learned.present.insert(reference.clone());
                    learned.columns.insert((reference, column));
                } else if let (Some(_), Expr::Identifier(ident)) =
                    (self.whole_row_table(expr, scope), expr)
                {
                    learned.present.insert(fold(ident, self.dialect));
                }
                return learned;
            }
            Expr::BinaryOp { op, .. } => match op {
                And | Or | Xor | Spaceship => return learned,
                _ => return self.proven_chain(expr, scope),
            },
            Expr::In {
                expr: inner,
                target: InTarget::List(_),
                ..
            } => return self.proven(inner, scope),
            Expr::In {
                target: InTarget::Subquery(_) | InTarget::Unnest(_) | InTarget::Table { .. },
                ..
            }
            | Expr::AnyOp { .. } => return learned,
            Expr::Between { expr: inner, .. } => return self.proven(inner, scope),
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
                let of_rows = self.per_group && is_aggregate_call(expr, self.dialect);
                if func.over.is_none()
                    && !of_rows
                    && self.is_strict_call(&function_name(func), &args, scope)
                {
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

    fn proven_all(&self, parts: &[&Expr], scope: &Scope) -> Learned {
        { parts.iter() }.fold(Learned::default(), |learned, part| {
            learned.union(self.proven(part, scope))
        })
    }

    fn proven_rows(&self, sides: [&Expr; 2], scope: &Scope) -> Learned {
        match sides.into_iter().all(is_row) {
            true => (self.proven_row(sides[0], scope)).union(self.proven_row(sides[1], scope)),
            false => Learned::default(),
        }
    }

    fn proven_row(&self, expr: &Expr, scope: &Scope) -> Learned {
        let by_field = matches!(
            self.dialect,
            SqlDialect::Postgres(_) | SqlDialect::MySql(_) | SqlDialect::Sqlite
        );
        let items = row_items(expr).filter(|_| by_field).unwrap_or_default();
        self.proven_all(&items, scope)
    }

    fn proven_chain(&self, expr: &Expr, scope: &Scope) -> Learned {
        use BinaryOperator::*;
        let mut learned = Learned::default();
        let mut first = expr;
        for key in ExprKey::chain(expr) {
            match first {
                Expr::BinaryOp { left, op, right } if !matches!(op, And | Or | Xor | Spaceship) => {
                    learned.exprs.insert(key);
                    learned = learned.union(self.proven(right, scope));
                    first = left;
                }
                _ => break,
            }
        }
        learned.union(self.proven(first, scope))
    }
}

fn is_row(expr: &Expr) -> bool {
    matches!(strip(expr), Expr::Subquery(_)) || row_items(expr).is_some()
}

fn compared(term: &Expr) -> Option<(&'static [Known], &Expr, &[Expr])> {
    const EQUAL: [Known; 4] = shape!["condition" "" "=" ""];
    const LISTED: [Known; 6] = shape!["condition" "" "in" "(" "" ")"];
    match term {
        Expr::BinaryOp { left, op, right } if *op == BinaryOperator::Eq => {
            let column_first = matches!(**left, Expr::Identifier(_) | Expr::CompoundIdentifier(_));
            let sides = if column_first {
                (left, right)
            } else {
                (right, left)
            };
            Some((&EQUAL, sides.0, std::slice::from_ref(sides.1)))
        }
        _ => super::ast::listed(term).map(|(column, list)| (&LISTED[..], column, list)),
    }
}
