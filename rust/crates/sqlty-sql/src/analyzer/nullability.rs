use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use sqlparser::ast::InTarget;
use sqlparser::ast::{
    AccessExpr, BinaryOperator, CastKind, DataType, Expr, FunctionArguments, Ident, Join,
    JoinConstraint, JoinOperator, Query, Select, SelectItem, SetExpr, Subscript, TableFactor,
    TableWithJoins, Value,
};

use super::ast::{conjuncts, has_placeholder, strip, tests_null};
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::expr::is_binary_charset;
use super::facts::{merge, Facts, Joins, Learned};
use super::functions::{arg_list, function_name, positional_args};
use super::grouping::position;
use super::hashing::ExprKey;
use super::inference::{
    binary_rules, function_rules, typed_by_rule, BinaryRule, FunctionNullability, RuleNullability,
};
use super::input::{BOUND, PSYCOPG};
use super::json::Extracted;
use super::memo::{first_column, Reporting};
use super::merged_star::MAX_JOINED;
use super::names::{split_access, table_key};
use super::narrowing::{both, either};
use super::registry::{lookup, Behavior};
use super::resolve::{ColumnRef, Resolved};
use super::sources::{table_source, Scope, Source};
use super::type_algebra::{operand_type, python_kind};
use super::typed::Typed;
use crate::catalog::{fold, SchemaColumn};
use crate::column::{all_nullable, any_nullable, Column, Nullability, Nulls};

impl Analyzer<'_> {
    pub(super) fn declared_nullability(&self, resolved: &Resolved<'_, '_>) -> Nulls {
        let (table, column) = (&*resolved.table, &*resolved.column);
        match &resolved.found {
            ColumnRef::Schema(_) if self.checked_non_null(table, &[column]) => {
                Nulls::declared(true)
            }
            ColumnRef::Schema(SchemaColumn {
                not_null: false,
                generated: Some(expr),
                ..
            }) => {
                let scope = Scope::from(vec![Source::named(table.to_string(), table.to_string())]);
                self.nullability(expr, &scope, &Facts::default())
            }
            found => found.nulls(),
        }
    }

    pub(super) fn null_extended(&self, from: &[TableWithJoins]) -> Vec<String> {
        self.outer_joins(from).extended
    }

    pub(super) fn outer_joins(&self, from: &[TableWithJoins]) -> Joins {
        let mut extended = Joins::default();
        for table in from {
            self.group(table, &mut extended);
        }
        extended
    }

    fn group<'f>(
        &self,
        table: &'f TableWithJoins,
        extended: &mut Joins,
    ) -> Vec<(String, Option<&'f TableFactor>)> {
        let mut left = self.factor_references(&table.relation, extended);
        for join in &table.joins {
            let right = self.factor_references(&join.relation, extended);
            let extend = |inner: &[(String, Option<&TableFactor>)],
                          outer: &[(String, Option<&TableFactor>)],
                          extended: &mut Joins| {
                let found = self.joins_a_reference(inner, outer, join, &extended.extended);
                if let Some((key, always)) = found {
                    if always {
                        return;
                    }
                    extended.matched.push((outer[0].0.clone(), key));
                }
                extended
                    .extended
                    .extend(outer.iter().map(|(reference, _)| reference.clone()));
            };
            match &join.join_operator {
                JoinOperator::Left(_) | JoinOperator::LeftOuter(_) | JoinOperator::OuterApply
                    if !self.always_matches(join) =>
                {
                    extend(&left, &right, extended);
                }
                JoinOperator::Right(_) | JoinOperator::RightOuter(_) => {
                    extend(&right, &left, extended);
                }
                JoinOperator::FullOuter(_) => {
                    let names = |side: &[(String, _)]| -> Vec<String> {
                        side.iter()
                            .map(|(reference, _)| reference.clone())
                            .collect()
                    };
                    let sides = [names(&left), names(&right)];
                    extended.extended.extend(sides.iter().flatten().cloned());
                    if left.len() + right.len() <= MAX_JOINED {
                        extended.full.push(sides);
                    }
                }
                _ => {}
            }
            left.extend(right);
        }
        left
    }

    fn always_matches(&self, join: &Join) -> bool {
        let unconditional = match &join.join_operator {
            JoinOperator::Left(constraint) | JoinOperator::LeftOuter(constraint) => {
                matches!(constraint, JoinConstraint::On(on) if is_true(on))
            }
            other => matches!(other, JoinOperator::OuterApply),
        };
        unconditional
            && matches!(&join.relation, TableFactor::Derived { subquery, .. } if self.always_returns_a_row(subquery))
    }

    fn factor_references<'f>(
        &self,
        factor: &'f TableFactor,
        extended: &mut Joins,
    ) -> Vec<(String, Option<&'f TableFactor>)> {
        match factor {
            TableFactor::NestedJoin {
                table_with_joins,
                alias: None,
            } => self
                .group(table_with_joins, extended)
                .into_iter()
                .map(|(reference, _)| (reference, None))
                .collect(),
            other => vec![(table_source(other, self.dialect).reference, Some(other))],
        }
    }

    fn joins_a_reference(
        &self,
        inner: &[(String, Option<&TableFactor>)],
        outer: &[(String, Option<&TableFactor>)],
        join: &Join,
        extended: &[String],
    ) -> Option<(Vec<(String, String)>, bool)> {
        let (JoinOperator::Left(JoinConstraint::On(on))
        | JoinOperator::LeftOuter(JoinConstraint::On(on))
        | JoinOperator::Right(JoinConstraint::On(on))
        | JoinOperator::RightOuter(JoinConstraint::On(on))) = &join.join_operator
        else {
            return None;
        };
        let ([(parent, Some(parent_factor))], false) = (outer, self.dialect == SqlDialect::Sqlite)
        else {
            return None;
        };
        let parent_key = self.base_table(parent_factor)?;
        let mut pairs = Vec::new();
        for condition in conjuncts(on) {
            let Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } = condition
            else {
                return None;
            };
            let (Some(a), Some(b)) = (self.qualified(left), self.qualified(right)) else {
                return None;
            };
            let ((child, column), (_, referred)) = match (a.0 == *parent, b.0 == *parent) {
                (false, true) => (a, b),
                (true, false) => (b, a),
                _ => return None,
            };
            pairs.push((child, column, referred));
        }
        let child = pairs.first()?.0.clone();
        if pairs.iter().any(|(reference, _, _)| *reference != child) || extended.contains(&child) {
            return None;
        }
        let child_key = inner
            .iter()
            .find(|(reference, _)| *reference == child)
            .and_then(|(_, factor)| self.base_table((*factor)?))?;
        let pairs: Vec<_> = pairs.into_iter().map(|(_, c, r)| (c, r)).collect();
        if self.references(&child_key, &parent_key, &pairs, true) {
            return Some((Vec::new(), true));
        }
        self.references(&child_key, &parent_key, &pairs, false)
            .then(|| {
                (
                    pairs.into_iter().map(|(c, _)| (child.clone(), c)).collect(),
                    false,
                )
            })
    }

    fn references(
        &self,
        child: &str,
        parent: &str,
        pairs: &[(String, String)],
        not_null: bool,
    ) -> bool {
        let required = |name: &String| {
            self.schema
                .table(child)
                .is_some_and(|columns| columns.iter().any(|c| c.name == *name && c.not_null))
        };
        self.schema.foreign_keys(child).any(|fk| {
            fk.table == parent
                && fk.columns.len() == pairs.len()
                && (!not_null || fk.columns.iter().all(required))
                && fk
                    .columns
                    .iter()
                    .zip(&fk.referred)
                    .all(|(column, referred)| {
                        pairs.iter().any(|(c, r)| c == column && r == referred)
                    })
                && pairs.iter().all(|(c, r)| {
                    fk.columns
                        .iter()
                        .zip(&fk.referred)
                        .any(|(column, referred)| c == column && r == referred)
                })
        })
    }

    fn finds_its_reference(&self, query: &Query, scope: &Scope, facts: &Facts) -> bool {
        let SetExpr::Select(select) = query.body.as_ref() else {
            return false;
        };
        let ([from], Some(selection), None, None, false) = (
            select.from.as_slice(),
            &select.selection,
            &select.having,
            &query.limit_clause,
            self.dialect == SqlDialect::Sqlite,
        ) else {
            return false;
        };
        if !from.joins.is_empty()
            || is_grouped(select)
            || aggregates(select, self.dialect)
            || select.distinct.is_some()
        {
            return false;
        }
        let Some(parent) = self.base_table(&from.relation) else {
            return false;
        };
        let inner = table_source(&from.relation, self.dialect);
        let mut child = None;
        let mut pairs = Vec::new();
        for condition in conjuncts(selection) {
            let Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq,
                right,
            } = condition
            else {
                return false;
            };
            let (Some(a), Some(b)) = (self.qualified(left), self.qualified(right)) else {
                return false;
            };
            let ((referred, outer), outer_expr) =
                match (a.0 == inner.reference, b.0 == inner.reference) {
                    (true, false) => ((a.1, b), right),
                    (false, true) => ((b.1, a), left),
                    _ => return false,
                };
            let Some((reference, table, column)) = self.locate_column(outer_expr, scope) else {
                return false;
            };
            if child.get_or_insert_with(|| (reference.clone(), table.clone()))
                != &(reference, table)
                || column != outer.1
                || !self.nullability(outer_expr, scope, facts).is_non_null()
            {
                return false;
            }
            pairs.push((column, referred));
        }
        let child = child.and_then(|(_, child)| self.schema.table_id(&child));
        child.is_some_and(|child| {
            let itself = child == parent
                && pairs.iter().all(|(column, referred)| column == referred)
                && self.schema.unique_keys(&parent).is_some_and(|keys| {
                    keys.iter().any(|key| {
                        key.iter()
                            .all(|name| pairs.iter().any(|(column, _)| column == name))
                    })
                });
            itself || self.references(child, &parent, &pairs, false)
        })
    }

    fn base_table(&self, factor: &TableFactor) -> Option<String> {
        let TableFactor::Table {
            name, args: None, ..
        } = factor
        else {
            return None;
        };
        let key = table_key(name, self.dialect);
        if self.virtuals.get(&key).is_some() {
            return None;
        }
        self.schema.table_id(&key).map(str::to_string)
    }

    fn qualified(&self, expr: &Expr) -> Option<(String, String)> {
        match expr {
            Expr::Nested(inner) => self.qualified(inner),
            Expr::CompoundIdentifier(parts) => match parts.as_slice() {
                [reference, column] => {
                    Some((reference.value.to_lowercase(), fold(column, self.dialect)))
                }
                _ => None,
            },
            _ => None,
        }
    }
}

fn is_true(expr: &Expr) -> bool {
    match expr {
        Expr::Nested(inner) => is_true(inner),
        Expr::Value(value) => matches!(value.value, Value::Boolean(true)),
        _ => false,
    }
}

fn frame_holds_current_row(over: Option<&sqlparser::ast::WindowType>) -> bool {
    use sqlparser::ast::{WindowFrameBound::*, WindowType};
    match over {
        Some(WindowType::WindowSpec(spec)) => spec.window_frame.as_ref().is_none_or(|frame| {
            !matches!(frame.start_bound, Following(_))
                && !matches!(frame.end_bound, Some(Preceding(_)))
        }),
        _ => false,
    }
}

pub(super) fn rows_pass_where(select: &Select, dialect: SqlDialect) -> bool {
    select.having.is_none() && (is_grouped(select) || !aggregates(select, dialect))
}

pub(super) fn aggregates(select: &Select, dialect: SqlDialect) -> bool {
    select.projection.iter().any(|item| match item {
        SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } => {
            contains_aggregate(expr, dialect)
        }
        _ => false,
    })
}

fn contains_aggregate(expr: &Expr, dialect: SqlDialect) -> bool {
    let within = |inner: &Expr| contains_aggregate(inner, dialect);
    match expr {
        Expr::Function(func) => {
            let name = function_name(func);
            let args = positional_args(&func.args);
            let scalar_min_max = matches!(name.as_str(), "MIN" | "MAX") && args.len() >= 2;
            let mysql_any_value = matches!(dialect, SqlDialect::MySql(_)) && name == "ANY_VALUE";
            (func.over.is_none()
                && !scalar_min_max
                && !mysql_any_value
                && (matches!(name.as_str(), "COUNT" | "REGR_COUNT")
                    || lookup(&name).is_some_and(super::registry::FunctionInfo::is_aggregate)))
                || args.into_iter().any(within)
        }
        Expr::Nested(inner)
        | Expr::UnaryOp { expr: inner, .. }
        | Expr::Cast { expr: inner, .. }
        | Expr::IsNull(inner)
        | Expr::IsNotNull(inner) => within(inner),
        Expr::BinaryOp { left, right, .. } => within(left) || within(right),
        Expr::Case {
            operand,
            conditions,
            else_result,
            ..
        } => {
            operand.as_deref().is_some_and(within)
                || conditions
                    .iter()
                    .any(|when| within(&when.condition) || within(&when.result))
                || else_result.as_deref().is_some_and(within)
        }
        _ => false,
    }
}

fn is_nonzero_number(expr: &Expr) -> bool {
    match expr {
        Expr::Nested(inner) => is_nonzero_number(inner),
        Expr::Value(value) => match &value.value {
            Value::Number(digits, _) => digits.parse::<f64>().is_ok_and(|n| n != 0.0),
            _ => false,
        },
        _ => false,
    }
}

fn is_now(expr: &Expr) -> bool {
    matches!(expr, Expr::Value(value) if matches!(&value.value, Value::SingleQuotedString(s) if s.eq_ignore_ascii_case("now")))
}

fn rolled_up(select: &Select) -> Vec<&Expr> {
    fn sets<'s>(expr: &'s Expr, into: &mut Vec<&'s Expr>) {
        match expr {
            Expr::Rollup(items) | Expr::Cube(items) | Expr::GroupingSets(items) => {
                items.iter().flatten().for_each(|item| sets(item, into));
            }
            Expr::Tuple(items) => items.iter().for_each(|item| sets(item, into)),
            Expr::Function(func) if matches!(&*function_name(func), "ROLLUP" | "CUBE") => {
                (positional_args(&func.args).into_iter()).for_each(|item| sets(item, into));
            }
            other => into.push(other),
        }
    }
    let sqlparser::ast::GroupByExpr::Expressions(by, modifiers) = &select.group_by else {
        return Vec::new();
    };
    let mut found = Vec::new();
    by.iter()
        .filter(|expr| !modifiers.is_empty() || is_grouping_set(expr))
        .for_each(|expr| sets(expr, &mut found));
    found
}

fn is_grouping_set(expr: &Expr) -> bool {
    matches!(
        expr,
        Expr::Rollup(_) | Expr::Cube(_) | Expr::GroupingSets(_)
    )
}

fn is_grouped(select: &Select) -> bool {
    match &select.group_by {
        sqlparser::ast::GroupByExpr::Expressions(by, modifiers) if modifiers.is_empty() => {
            let aggregate_all = |expr: &Expr| {
                matches!(expr, Expr::Tuple(items) if items.is_empty()) || is_grouping_set(expr)
            };
            !by.is_empty() && !by.iter().any(aggregate_all)
        }
        _ => false,
    }
}

impl<'a> Analyzer<'a> {
    pub(super) fn select_facts(&self, select: &Select, scope: &Scope) -> Facts {
        let mut facts = self.facts.clone();
        facts.forget_exprs();
        facts.join_all(self.outer_joins(&select.from));
        facts = self.with_using(facts);
        facts.grouped = is_grouped(select);
        facts.one_group = !facts.grouped && aggregates(select, self.dialect);
        facts.given_rows = facts.one_group && self.rows_are_given(select);
        let sets = rolled_up(select);
        facts.by_sets = !sets.is_empty();
        for expr in &sets {
            let expr = self.grouped_item(expr, select, scope);
            if let Some(merged) = self.merged_key(expr, scope) {
                Rc::make_mut(&mut facts.rolled_up_merged).insert(merged);
            } else if let Some((reference, _, column)) = self.locate_column(expr, scope) {
                facts.roll_up(reference, column);
            } else {
                Rc::make_mut(&mut facts.rolled_up_exprs).insert(ExprKey::of(expr));
            }
        }
        let facts = self.narrow_select(select, scope, &facts);
        let Some(having) = select.having.as_ref().filter(|_| !sets.is_empty()) else {
            return facts;
        };
        let mut groups = self.clone();
        groups.per_group = true;
        facts.lift(groups.learn(having, true, scope))
    }

    fn grouped_item<'e>(&self, key: &'e Expr, select: &'e Select, scope: &Scope) -> &'e Expr {
        let item = match (strip(key), position(key, self.dialect)) {
            (_, Some(at)) => {
                let at = usize::try_from(at).ok().and_then(|at| at.checked_sub(1));
                at.and_then(|at| select.projection.get(at))
            }
            (Expr::Identifier(name), None) if !self.resolves(key, scope) => {
                let name = fold(name, self.dialect);
                select.projection.iter().find(|item| {
                    matches!(item, SelectItem::ExprWithAlias { alias, .. } if fold(alias, self.dialect) == name)
                })
            }
            _ => None,
        };
        match item {
            Some(SelectItem::ExprWithAlias { expr, .. } | SelectItem::UnnamedExpr(expr)) => {
                strip(expr)
            }
            _ => strip(key),
        }
    }

    pub(super) fn column_key(&self, name: &str) -> String {
        fold(&Ident::with_quote('"', name), self.dialect)
    }

    #[recursive::recursive]
    pub(super) fn nullability(&self, expr: &Expr, scope: &Scope, facts: &Facts) -> Nulls {
        if let Some(known) = self.known_nullability(expr, facts) {
            return self.known_from(expr, known, scope, facts);
        }
        let of = |inner: &Expr| self.nullability(inner, scope, facts);
        match expr {
            Expr::Nested(inner) | Expr::Collate { expr: inner, .. } => of(inner),
            Expr::Convert {
                expr: inner,
                data_type: None,
                charset: Some(charset),
                ..
            } if !is_binary_charset(charset)
                && self
                    .expr(inner, scope)
                    .is_ok_and(|typed| python_kind(&typed) == Some("bytes")) =>
            {
                Nulls::NULLABLE
            }
            Expr::Convert {
                expr: inner,
                is_try: false,
                data_type,
                ..
            } => match data_type {
                Some(data_type) if self.mysql_cast_can_fail(inner, data_type, scope) => {
                    Nulls::NULLABLE
                }
                _ => of(inner),
            },
            Expr::Cast {
                expr: inner,
                kind,
                data_type,
                ..
            } => match kind {
                CastKind::TryCast | CastKind::SafeCast => Nulls::NULLABLE,
                _ if self.mysql_cast_can_fail(inner, data_type, scope) => Nulls::NULLABLE,
                _ => of(inner),
            },
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => {
                self.column_nullability(expr, scope, facts)
            }
            Expr::Value(value) => match &value.value {
                Value::Null => Nulls::NULL,
                Value::Placeholder(text) if PSYCOPG.contains(&text.as_str()) => {
                    self.param_nulls.set(true);
                    Nulls::parameter(Nullability::Nullable)
                }
                Value::Placeholder(text) if BOUND.contains(&text.as_str()) => {
                    Nulls::parameter(Nullability::Unknown).narrowed()
                }
                Value::Placeholder(_) => Nulls::parameter(Nullability::Unknown),
                _ => Nulls::NON_NULL,
            },
            Expr::TypedString(_) | Expr::Interval(_) | Expr::Tuple(_) | Expr::Exists { .. } => {
                Nulls::NON_NULL
            }
            _ if tests_null(expr) => Nulls::NON_NULL,
            Expr::Array(array) => self.non_null_over(|| any_nullable(array.elem.iter().map(of))),
            Expr::UnaryOp { expr: inner, .. }
            | Expr::IsJson { expr: inner, .. }
            | Expr::IsNormalized { expr: inner, .. } => of(inner),
            Expr::BinaryOp { left, op, right } => match self.json_extract(expr, scope) {
                Some(value) if !value.missing => of(left),
                _ => self.binary_nullability((expr, left, op, right), scope, facts),
            },
            Expr::Between {
                expr: inner,
                low,
                high,
                ..
            } => {
                let of = |inner: &Expr| self.operand_nullability(inner, scope, facts);
                any_nullable([of(inner), of(low), of(high)])
            }
            Expr::In {
                expr: inner,
                target: InTarget::List(list),
                ..
            } => {
                let of = |inner: &Expr| self.operand_nullability(inner, scope, facts);
                any_nullable(std::iter::once(of(inner)).chain(list.iter().map(of)))
            }
            Expr::MemberOf(member) => any_nullable([of(&member.value), of(&member.array)]),
            Expr::AtTimeZone {
                timestamp,
                time_zone,
            } => any_nullable([of(timestamp), of(time_zone)]),
            Expr::In {
                expr: inner,
                target: InTarget::Subquery(subquery),
                ..
            } => any_nullable([
                self.operand_nullability(inner, scope, facts),
                match &*self.subquery_columns(subquery, scope, Reporting::Silent) {
                    Ok(Some(columns)) => any_nullable(columns.iter().map(Column::nulls)),
                    _ => Nulls::UNKNOWN,
                },
            ]),
            Expr::In {
                expr: inner,
                target: InTarget::Unnest(array_expr),
                ..
            } => any_nullable([
                of(inner),
                self.element_nullability(array_expr, scope, facts),
            ]),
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
            } => any_nullable([of(inner), of(pattern)]),
            Expr::AnyOp { left, right, .. } | Expr::AllOp { left, right, .. } => {
                any_nullable([of(left), self.element_nullability(right, scope, facts)])
            }
            Expr::Prefixed { value: inner, .. }
            | Expr::Extract { expr: inner, .. }
            | Expr::Ceil { expr: inner, .. }
            | Expr::Floor { expr: inner, .. } => of(inner),
            Expr::Position { expr: inner, r#in } => any_nullable([of(inner), of(r#in)]),
            Expr::Overlay {
                expr: inner,
                overlay_what,
                overlay_from,
                overlay_for,
            } => any_nullable(
                [of(inner), of(overlay_what), of(overlay_from)]
                    .into_iter()
                    .chain(overlay_for.as_deref().map(of)),
            ),
            Expr::Substring {
                expr: inner,
                substring_from,
                substring_for,
                ..
            } => self.substring_nullability(
                inner,
                substring_from.as_deref(),
                substring_for.as_deref(),
                scope,
                facts,
            ),
            Expr::Trim {
                expr: inner,
                trim_what,
                trim_characters,
                ..
            } => any_nullable(
                std::iter::once(of(inner))
                    .chain(trim_what.as_deref().map(of))
                    .chain(trim_characters.iter().flatten().map(of)),
            ),
            Expr::Subquery(query) => {
                if self.always_returns_a_row(query) || self.finds_its_reference(query, scope, facts)
                {
                    self.subquery_column(query, scope)
                } else {
                    Nulls::NULLABLE
                }
            }
            Expr::Case {
                operand,
                conditions,
                else_result,
                ..
            } => self.case_nullability(
                operand.as_deref(),
                conditions,
                else_result.as_deref(),
                scope,
                facts,
            ),
            Expr::CompoundFieldAccess { root, access_chain } => {
                self.access_nullability(root, access_chain, scope, facts)
            }
            Expr::Function(func) => self.function_nullability(func, scope, facts),
            _ => Nulls::UNKNOWN,
        }
    }

    pub(super) fn always_null(&self, expr: &Expr, scope: &Scope, facts: &Facts) -> bool {
        if !matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_))
            || (!facts.knows_null() && facts.cases.is_empty())
        {
            return false;
        }
        let Some(resolved) = self.resolve_reference(expr, scope) else {
            return false;
        };
        if matches!(self.dialect, SqlDialect::MySql(_))
            && self.declared_nullability(&resolved).is_non_null()
        {
            return false;
        }
        let (reference, column) = (&*resolved.reference, &*resolved.column);
        if self.merges_both_sides(expr, scope) {
            return false;
        }
        let null = |facts: &Facts| {
            facts.is_null(reference, column) && !facts.is_non_null(reference, column)
        };
        null(facts) || (!facts.cases.is_empty() && facts.cases().all(|case| null(&case)))
    }

    fn column_nullability(&self, expr: &Expr, scope: &Scope, facts: &Facts) -> Nulls {
        let Some(resolved) = self.resolve_reference(expr, scope) else {
            return Nulls::NULLABLE.undecided();
        };
        match &resolved.merged {
            Some((sources, merged)) => self.merged_nulls(merged, sources, facts),
            None => self.resolved_nulls(&resolved, facts),
        }
    }

    pub(super) fn resolved_nulls(&self, resolved: &Resolved, facts: &Facts) -> Nulls {
        let declared = self.declared_nullability(resolved);
        let (reference, table, column) =
            (&*resolved.reference, &*resolved.table, &*resolved.column);
        let mut nullability = facts.column(reference, column, declared);
        if !nullability.is_non_null()
            && !facts.is_rolled_up(reference, column)
            && self.shares_a_name(resolved, facts)
        {
            nullability = nullability.narrowed();
        }
        if nullability.is_non_null()
            || !(facts.column(reference, column, Nulls::NON_NULL)).is_non_null()
        {
            return nullability;
        }
        let mut columns: Vec<&str> = facts.null_columns(reference).collect();
        if columns.is_empty() {
            return nullability;
        }
        columns.push(column);
        if self.checked_non_null(table, &columns) {
            nullability.narrowed()
        } else {
            nullability
        }
    }

    fn coalesces_checked_group(&self, args: &[&Expr], scope: &Scope, facts: &Facts) -> bool {
        let mut by_relation: Vec<(String, String, Vec<String>)> = Vec::new();
        for arg in args {
            if !matches!(arg, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
                continue;
            }
            let Some((reference, table, column)) = self.locate_column(arg, scope) else {
                continue;
            };
            if !(facts.column(&reference, &column, Nulls::NON_NULL)).is_non_null() {
                continue;
            }
            match by_relation.iter_mut().find(|(r, _, _)| *r == reference) {
                Some((_, _, columns)) => columns.push(column),
                None => by_relation.push((reference, table, vec![column])),
            }
        }
        by_relation.iter().any(|(_, table, columns)| {
            let columns: Vec<&str> = columns.iter().map(String::as_str).collect();
            self.checked_non_null(table, &columns)
        })
    }

    fn mysql_cast_can_fail(&self, inner: &Expr, data_type: &DataType, scope: &Scope) -> bool {
        let target = data_type.to_string().to_uppercase();
        let temporal = target.starts_with("DATE") || target.starts_with("TIME") || target == "YEAR";
        let text = (target.starts_with("CHAR") || target.starts_with("NCHAR"))
            && !target.contains("BINARY");
        matches!(self.dialect, SqlDialect::MySql(_))
            && (temporal || text)
            && self.expr(inner, scope).is_ok_and(|typed| {
                if temporal {
                    typed.is_known()
                        && !matches!(
                            operand_type(&typed),
                            Some("DATE" | "DATETIME" | "TIMESTAMP" | "TIME")
                        )
                } else {
                    python_kind(&typed) == Some("bytes")
                }
            })
    }

    fn operand_nullability(&self, expr: &Expr, scope: &Scope, facts: &Facts) -> Nulls {
        match expr {
            Expr::Tuple(items) => any_nullable(
                items
                    .iter()
                    .map(|item| self.operand_nullability(item, scope, facts)),
            ),
            Expr::Nested(inner) => self.operand_nullability(inner, scope, facts),
            _ => self.nullability(expr, scope, facts),
        }
    }

    fn known_from(&self, expr: &Expr, known: Nullability, scope: &Scope, facts: &Facts) -> Nulls {
        match known {
            Nullability::NonNull => {
                self.non_null_over(|| self.nullability(expr, scope, &facts.without_exprs()))
            }
            _ => Nulls::NULLABLE,
        }
    }

    fn known_nullability(&self, expr: &Expr, facts: &Facts) -> Option<Nullability> {
        if !facts.knows_exprs() {
            return None;
        }
        self.keyed_nullability(expr, ExprKey::of(expr), facts)
    }

    fn keyed_nullability(&self, expr: &Expr, key: ExprKey, facts: &Facts) -> Option<Nullability> {
        let in_rows = !facts.by_sets && facts.non_null_exprs.contains(&key);
        let known = match facts.group_exprs.contains(&key) {
            true => Nullability::NonNull,
            false if facts.rolled_up_exprs.contains(&key) => Nullability::Nullable,
            false if in_rows => Nullability::NonNull,
            false => return None,
        };
        if has_placeholder(expr) {
            self.param_nulls.set(true);
        }
        Some(known)
    }

    fn binary_nullability(&self, operation: Operation<'_>, scope: &Scope, facts: &Facts) -> Nulls {
        if !matches!(operation.1, Expr::BinaryOp { .. }) {
            return self.spine_nullability(&[operation], &[Level::default()], 0, scope, facts);
        }
        let spine = operator_spine(operation);
        let mut levels: Vec<Level> = spine.iter().map(|_| Level::default()).collect();
        if facts.knows_exprs() {
            for (level, key) in levels.iter_mut().zip(ExprKey::chain(operation.0)) {
                level.key = Some(key);
            }
        }
        self.spine_nullability(&spine, &levels, 0, scope, facts)
    }

    fn agreed_rule(&self, op: &BinaryOperator) -> Option<&'static BinaryRule> {
        let mut rules = binary_rules(op)
            .iter()
            .filter(|rule| rule.in_dialect(self.dialect, self.schema.server()));
        rules.next().filter(|first| {
            let mut last = *first;
            rules.all(|rule| {
                last = rule;
                rule.nullability == first.nullability
            }) && !last.reads_left()
                && !last.reads_right()
        })
    }

    #[recursive::recursive]
    fn spine_typed(
        &self,
        spine: &[Operation<'_>],
        levels: &[Level],
        at: usize,
        scope: &Scope,
    ) -> Typed {
        levels[at]
            .typed
            .get_or_init(|| {
                let Ok(typed) = self.operator_typed(spine[at], &|operand| {
                    Ok(self.operand_typed(spine, levels, at, operand, scope))
                });
                typed
            })
            .clone()
    }

    fn operand_typed(
        &self,
        spine: &[Operation<'_>],
        levels: &[Level],
        at: usize,
        operand: &Expr,
        scope: &Scope,
    ) -> Typed {
        match spine.get(at + 1) {
            Some(child) if std::ptr::eq(operand, child.0) => {
                self.spine_typed(spine, levels, at + 1, scope)
            }
            _ => {
                let Ok(typed) = self.expr(operand, scope);
                typed
            }
        }
    }

    #[recursive::recursive]
    fn spine_extract<'l>(
        &self,
        spine: &[Operation<'_>],
        levels: &'l [Level],
        at: usize,
        scope: &Scope,
    ) -> Option<&'l Extracted> {
        let &(_, left, op, right) = spine.get(at)?;
        let shape = || {
            let child = spine
                .get(at + 1)
                .filter(|child| std::ptr::eq(left, child.0));
            child
                .and_then(|_| self.spine_extract(spine, levels, at + 1, scope))
                .map_or_else(|| self.shape_of(left, scope), |value| value.shape.clone())
        };
        let base = || self.operand_typed(spine, levels, at, left, scope);
        let extract = || self.extracted(op, right, base, shape);
        levels.get(at)?.extracted.get_or_init(extract).as_ref()
    }

    #[recursive::recursive]
    fn spine_nullability(
        &self,
        spine: &[Operation<'_>],
        levels: &[Level],
        at: usize,
        scope: &Scope,
        facts: &Facts,
    ) -> Nulls {
        use BinaryOperator::*;
        let (node, left, op, right) = spine[at];
        if at > 0 {
            let known = levels
                .get(at)
                .and_then(|level| level.key)
                .and_then(|key| self.keyed_nullability(node, key, facts));
            if let Some(known) = known {
                return self.known_from(node, known, scope, facts);
            }
        }
        let of = |inner: &Expr| match spine.get(at + 1) {
            Some(child) if std::ptr::eq(inner, child.0) => {
                self.spine_nullability(spine, levels, at + 1, scope, facts)
            }
            _ => self.operand_nullability(inner, scope, facts),
        };
        let extracted = || self.spine_extract(spine, levels, at, scope);
        if at > 0 && extracted().is_some_and(|value| !value.missing) {
            return of(left);
        }
        let typed = |operand: &Expr| Ok(self.operand_typed(spine, levels, at, operand, scope));
        if matches!(self.dialect, SqlDialect::MySql(_))
            && matches!(op, Plus | Minus)
            && [left, right]
                .iter()
                .any(|side| matches!(side, Expr::Interval(_)))
        {
            return Nulls::NULLABLE;
        }
        let found = match self.agreed_rule(op) {
            Some(rule) => Some(rule),
            None => self
                .binary_rule_by(left, op, right, &typed)
                .ok()
                .flatten()
                .map(|(rule, _)| rule),
        };
        if let Some(rule) = found {
            return match rule.nullability {
                RuleNullability::Operands => any_nullable([of(left), of(right)]),
                RuleNullability::Nullable => self.null_over(|| of(left), || of(right)),
                RuleNullability::NonNull => Nulls::NON_NULL,
                RuleNullability::ShortCircuit => {
                    let left_nullability = of(left);
                    if *op != And && !left_nullability.is_non_null() {
                        return any_nullable([left_nullability, of(right)]);
                    }
                    let Some(known) = self.stashed_known(spine, levels, facts, at, scope) else {
                        let cases = self.left_cases(spine, levels, at, *op == And, scope);
                        let right_nullability =
                            self.nullability(right, scope, &facts.with(merge(cases)));
                        return any_nullable([left_nullability, right_nullability]);
                    };
                    let right_nullability = self.nullability(right, scope, &known);
                    levels[at].known.set(Some(known));
                    any_nullable([left_nullability, right_nullability])
                }
                RuleNullability::NonzeroDivisor if !is_nonzero_number(right) => Nulls::NULLABLE,
                RuleNullability::NonzeroDivisor => any_nullable([of(left), of(right)]),
            };
        }
        any_nullable([of(left), of(right)])
    }

    fn stashed_known(
        &self,
        spine: &[Operation<'_>],
        levels: &[Level],
        facts: &Facts,
        at: usize,
        scope: &Scope,
    ) -> Option<Facts> {
        let (_, left, op, _) = spine[at];
        let truth = *op == BinaryOperator::And;
        let (known, operand) = match spine.get(at + 1) {
            Some(&(node, _, child_op, child_right))
                if std::ptr::eq(left, node) && child_op == op =>
            {
                (levels[at + 1].known.take()?, Some(child_right))
            }
            _ => (facts.clone(), None),
        };
        let mut cases = match operand {
            Some(operand) => self.learn_cases(operand, truth, scope),
            None => self.left_cases(spine, levels, at, truth, scope),
        };
        match cases.as_slice() {
            [_] => Some(known.and(cases.remove(0))),
            _ => None,
        }
    }

    fn left_cases(
        &self,
        spine: &[Operation<'_>],
        levels: &[Level],
        at: usize,
        truth: bool,
        scope: &Scope,
    ) -> Vec<Learned> {
        match spine.get(at + 1) {
            Some(child) if std::ptr::eq(spine[at].1, child.0) => {
                self.spine_cases(spine, levels, at + 1, truth, scope)
            }
            _ => self.learn_cases(spine[at].1, truth, scope),
        }
    }

    #[recursive::recursive]
    fn spine_cases(
        &self,
        spine: &[Operation<'_>],
        levels: &[Level],
        at: usize,
        truth: bool,
        scope: &Scope,
    ) -> Vec<Learned> {
        let (node, _, op, right) = spine[at];
        levels[at].cases[usize::from(truth)]
            .get_or_init(|| match op {
                BinaryOperator::And | BinaryOperator::Or => {
                    let left = self.left_cases(spine, levels, at, truth, scope);
                    let right = self.learn_cases(right, truth, scope);
                    if (*op == BinaryOperator::And) == truth {
                        both(left, right)
                    } else {
                        either(left, right)
                    }
                }
                _ => self.learn_cases(node, truth, scope),
            })
            .clone()
    }

    fn substring_nullability(
        &self,
        inner: &Expr,
        from: Option<&Expr>,
        length: Option<&Expr>,
        scope: &Scope,
        facts: &Facts,
    ) -> Nulls {
        let of = |inner: &Expr| self.nullability(inner, scope, facts);
        let by_pattern = matches!(self.dialect, SqlDialect::Postgres(_))
            && from.is_some_and(|from| {
                !matches!(self.expr(from, scope), Ok(typed) if python_kind(&typed) == Some("int"))
            });
        let value = of(inner);
        let missed = if by_pattern {
            value.may_miss()
        } else {
            Nulls::NON_NULL
        };
        any_nullable(
            [value, missed]
                .into_iter()
                .chain(from.map(of))
                .chain(length.map(of)),
        )
    }

    fn access_nullability(
        &self,
        root: &Expr,
        access_chain: &[AccessExpr],
        scope: &Scope,
        facts: &Facts,
    ) -> Nulls {
        let mut bare = root;
        while let Expr::Nested(inner) = bare {
            bare = inner;
        }
        let whole_row = match (bare, access_chain) {
            (Expr::Identifier(_), [AccessExpr::Dot(Expr::Identifier(_)), ..])
                if self.locate_column(bare, scope).is_none()
                    && self.whole_row_table(bare, scope).is_some() =>
            {
                split_access(bare, access_chain)
            }
            _ => split_access(root, access_chain),
        };
        let (root, chain) = whole_row;
        let mut result = self.nullability(&root, scope, facts);
        for access in chain {
            result = match access {
                AccessExpr::Subscript(Subscript::Index { index }) => {
                    self.null_over(|| result, || self.nullability(index, scope, facts))
                }
                AccessExpr::Subscript(Subscript::Slice { .. }) => result,
                AccessExpr::Dot(_) => result.may_miss(),
            };
        }
        result
    }

    fn element_nullability(&self, set: &Expr, scope: &Scope, facts: &Facts) -> Nulls {
        match set {
            Expr::Nested(inner) => self.element_nullability(inner, scope, facts),
            Expr::Subquery(query) => self.subquery_column(query, scope),
            _ => self.constructed_elements(set, scope, facts).map_or_else(
                || self.nullability(set, scope, facts).may_miss(),
                |(_, nullability)| nullability,
            ),
        }
    }

    #[recursive::recursive]
    pub(super) fn constructed_elements(
        &self,
        array: &Expr,
        scope: &Scope,
        facts: &Facts,
    ) -> Option<(Option<usize>, Nulls)> {
        let elements = match array {
            Expr::Nested(inner)
            | Expr::Cast {
                expr: inner,
                kind: CastKind::Cast | CastKind::DoubleColon,
                data_type: DataType::Array(_),
                ..
            } => return self.constructed_elements(inner, scope, facts),
            Expr::Array(array) => &array.elem,
            _ => return None,
        };
        let mut found = (Some(0), Nulls::NON_NULL);
        let (mut arrays, mut scalars) = (false, false);
        for element in elements {
            let (count, nullability) = match self.constructed_elements(element, scope, facts) {
                Some(inner) => {
                    arrays = true;
                    inner
                }
                None if self.is_array(element, scope) => {
                    (None, self.nullability(element, scope, facts).may_miss())
                }
                None => {
                    scalars = true;
                    (Some(1), self.nullability(element, scope, facts))
                }
            };
            let length = found.0.zip(count).map(|(length, more)| length + more);
            found = (length, any_nullable([found.1, nullability]));
        }
        Some(match arrays && scalars {
            true => (None, found.1.may_miss()),
            false => found,
        })
    }

    fn is_array(&self, element: &Expr, scope: &Scope) -> bool {
        !matches!(element, Expr::Value(_))
            && self
                .expr(element, scope)
                .is_ok_and(|typed| typed.sql().is_some_and(|sql| sql.starts_with("ARRAY")))
    }

    fn subquery_column(&self, query: &Query, scope: &Scope) -> Nulls {
        let columns = self.subquery_columns(query, scope, Reporting::Silent);
        first_column(&columns)
            .ok()
            .flatten()
            .map_or(Nulls::UNKNOWN, Column::nulls)
    }

    fn case_nullability(
        &self,
        operand: Option<&Expr>,
        conditions: &[sqlparser::ast::CaseWhen],
        else_result: Option<&Expr>,
        scope: &Scope,
        facts: &Facts,
    ) -> Nulls {
        let reached = |branch: &Facts| !branch.contradicts() || facts.contradicts();
        let mut skipped = facts.clone();
        let mut results = Vec::new();
        for when in conditions {
            let condition = match operand {
                Some(operand) => Expr::BinaryOp {
                    left: Box::new(operand.clone()),
                    op: BinaryOperator::Eq,
                    right: Box::new(when.condition.clone()),
                },
                None => when.condition.clone(),
            };
            {
                let taken = skipped.with(self.learn(&condition, true, scope));
                if reached(&taken) {
                    results.push(self.branch_nullability(&when.result, scope, &taken));
                }
            }
            let unmatched = self.learn_not_true(&condition, scope, &skipped);
            skipped = skipped
                .and(unmatched)
                .and(self.learn_skipped(&condition, scope));
        }
        if reached(&skipped) {
            results.push(else_result.map_or(Nulls::NULLABLE, |expr| {
                self.branch_nullability(expr, scope, &skipped)
            }));
        }
        any_nullable(results)
    }

    fn branch_nullability(&self, result: &Expr, scope: &Scope, facts: &Facts) -> Nulls {
        let nullability = self.nullability(result, scope, facts);
        let checked = self.checked(vec![Learned::default()], scope, facts);
        if nullability.is_non_null() || checked.len() < 2 {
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

    fn function_nullability(
        &self,
        func: &sqlparser::ast::Function,
        scope: &Scope,
        facts: &Facts,
    ) -> Nulls {
        let name = function_name(func);
        let info = lookup(&name);
        let args = positional_args(&func.args);
        let all_positional = arg_list(&func.args).len() == args.len();
        let of = |inner: &Expr| self.nullability(inner, scope, facts);
        let first = || args.first().map_or(Nulls::UNKNOWN, |arg| of(arg));
        let postgres = matches!(self.dialect, SqlDialect::Postgres(_));
        let null_over_first = || {
            let others = args.iter().skip(1).filter(|_| name != "NULLIF");
            self.null_over(
                || args.first().map_or(Nulls::NON_NULL, |arg| of(arg)),
                || any_nullable(others.map(|arg| of(arg))),
            )
        };

        if facts.lockstep && self.is_set_returning(func) {
            return null_over_first();
        }

        let declared = |nullability| {
            !matches!(
                nullability,
                FunctionNullability::Aggregate
                    | FunctionNullability::Strict
                    | FunctionNullability::Code
            )
        };
        if function_rules(&name)
            .iter()
            .any(|rule| declared(rule.nullability))
        {
            if let Ok(Some((rule, _))) = self.function_rule(&name, &args, scope) {
                match rule.nullability {
                    FunctionNullability::NonNull => {
                        return self.non_null_over(|| any_nullable(args.iter().map(|arg| of(arg))));
                    }
                    FunctionNullability::Nullable => return null_over_first(),
                    FunctionNullability::AllArguments
                        if self.coalesces_checked_group(&args, scope, facts) =>
                    {
                        return Nulls::declared(true);
                    }
                    FunctionNullability::AllArguments => {
                        let full = self.coalesced_nulls(&args, scope, facts);
                        return all_nullable(args.iter().map(|arg| of(arg)).chain(full));
                    }
                    FunctionNullability::Leading(k) => {
                        return any_nullable(args.iter().take(k).map(|arg| of(arg)));
                    }
                    _ => {}
                }
            }
        }
        if let ("ARRAY", FunctionArguments::Subquery(query)) = (name.as_str(), &func.args) {
            return self.non_null_over(|| self.subquery_column(query, scope));
        }
        if matches!(self.dialect, SqlDialect::MySql(_))
            && matches!(name.as_str(), "BIT_AND" | "BIT_OR" | "BIT_XOR")
        {
            return Nulls::NON_NULL;
        }
        if self.dialect == SqlDialect::Sqlite
            && matches!(
                name.as_str(),
                "TOTAL"
                    | "JSON_GROUP_ARRAY"
                    | "JSON_GROUP_OBJECT"
                    | "JSONB_GROUP_ARRAY"
                    | "JSONB_GROUP_OBJECT"
            )
        {
            return Nulls::NON_NULL;
        }
        if matches!(name.as_str(), "MIN" | "MAX") && args.len() >= 2 {
            return any_nullable(args.iter().map(|arg| of(arg)));
        }
        if matches!(self.dialect, SqlDialect::MySql(_)) && name == "ANY_VALUE" && !facts.one_group {
            let rows = facts.ungrouped_rows();
            return args
                .first()
                .map_or(Nulls::UNKNOWN, |arg| self.nullability(arg, scope, &rows));
        }
        let behavior = info.map_or(Behavior::Scalar, |info| info.behavior);
        if behavior != Behavior::Scalar {
            let rows = match func.over {
                Some(_) => facts.clone(),
                None => facts.ungrouped_rows(),
            };
            let in_rows = |value: Option<&Expr>| {
                value.map_or(Nulls::UNKNOWN, |value| {
                    self.nullability(value, scope, &rows)
                })
            };
            let framed = match &func.over {
                Some(sqlparser::ast::WindowType::WindowSpec(spec)) => spec.window_frame.is_some(),
                Some(_) => true,
                None => false,
            };
            let empty_possible = if func.over.is_some() {
                framed
            } else {
                !facts.grouped
            } || func.filter.is_some();
            return match behavior {
                _ if empty_possible || behavior == Behavior::NullOnFewRows => {
                    let ordered = func.within_group.first().map(|key| &key.expr);
                    let value = || in_rows(ordered.or(args.first().copied()));
                    let missing_row = match facts.given_rows && func.filter.is_none() {
                        true => Nulls::NON_NULL,
                        false => Nulls::NULLABLE,
                    };
                    self.null_over(value, || missing_row)
                }
                Behavior::AlwaysValued => self.non_null_over(|| in_rows(args.first().copied())),
                _ => in_rows(args.first().copied()),
            };
        }
        if name == "CURRENT_SETTING" && args.len() == 2 {
            return null_over_first();
        }
        if name == "STRING_TO_TABLE" && args.len() == 3 {
            return null_over_first();
        }
        match name.as_str() {
            "NVL" if self.coalesces_checked_group(&args, scope, facts) => Nulls::declared(true),
            "NVL" => all_nullable(args.iter().map(|arg| of(arg))),
            "IF" | "IIF" | "NVL2" if args.len() == 3 => any_nullable([of(args[1]), of(args[2])]),
            "LAG" | "LEAD" => match args.as_slice() {
                [value, _, default] => any_nullable([of(value), of(default)]),
                _ => Nulls::NULLABLE,
            },
            "MOD" if !postgres && args.get(1).is_some_and(|d| is_nonzero_number(d)) => {
                any_nullable(args.iter().map(|arg| of(arg)))
            }
            "MOD" if !postgres => Nulls::NULLABLE,
            "FIRST_VALUE" | "LAST_VALUE" if frame_holds_current_row(func.over.as_ref()) => first(),
            "FIRST_VALUE" | "LAST_VALUE" => Nulls::NULLABLE,
            "DATE" | "TIME" | "DATETIME" | "JULIANDAY" | "UNIXEPOCH"
                if self.dialect == SqlDialect::Sqlite =>
            {
                match args.as_slice() {
                    [] => Nulls::NON_NULL,
                    [time] if is_now(time) => Nulls::NON_NULL,
                    _ => Nulls::NULLABLE,
                }
            }
            _ if typed_by_rule(&name, self.dialect, self.schema.server()) && all_positional => {
                any_nullable(args.iter().map(|arg| of(arg)))
            }
            _ => match self
                .schema
                .function_strict(&table_key(&func.name, self.dialect), args.len())
            {
                Some(true) => any_nullable(args.iter().map(|arg| of(arg))),
                Some(false) => null_over_first(),
                None => self
                    .null_over(
                        || any_nullable(args.iter().map(|arg| of(arg))),
                        || Nulls::NON_NULL,
                    )
                    .undecided(),
            },
        }
    }
}

#[derive(Default)]
struct Level {
    typed: OnceCell<Typed>,
    extracted: OnceCell<Option<Extracted>>,
    cases: [OnceCell<Vec<Learned>>; 2],
    known: Cell<Option<Facts>>,
    key: Option<ExprKey>,
}

type Operation<'e> = (&'e Expr, &'e Expr, &'e BinaryOperator, &'e Expr);

fn operator_spine(top: Operation<'_>) -> Vec<Operation<'_>> {
    let mut spine = vec![top];
    let mut node = top.1;
    while let Expr::BinaryOp { left, op, right } = node {
        spine.push((node, left, op, right));
        node = left;
    }
    spine
}
