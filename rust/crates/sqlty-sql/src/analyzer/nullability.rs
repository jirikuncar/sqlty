use std::cell::{Cell, OnceCell};
use std::rc::Rc;

use sqlparser::ast::InTarget;
use sqlparser::ast::{
    AccessExpr, BinaryOperator, CastKind, DataType, Expr, FunctionArguments, Ident, Join,
    JoinConstraint, JoinOperator, Query, Select, SelectItem, SetExpr, Subscript, TableFactor,
    TableWithJoins, Value,
};

use super::ast::{conjuncts, has_placeholder};
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::expr::is_binary_charset;
use super::facts::{merge, Facts, Learned, Matched};
use super::functions::{arg_list, function_name, positional_args};
use super::hashing::ExprKey;
use super::inference::{
    aggregates_by_rule, binary_rules, function_rules, typed_by_rule, BinaryRule,
    FunctionNullability, RuleNullability,
};
use super::input::{BOUND, PSYCOPG};
use super::literals::DUCKDB;
use super::memo::{first_column, Reporting};
use super::names::{split_access, table_key};
use super::narrowing::{both, either};
use super::registry::{lookup, Behavior};
use super::resolve::{ColumnRef, Resolved};
use super::sources::{table_source, Scope, Source};
use super::type_algebra::{operand_type, python_kind};
use super::typed::Typed;
use crate::catalog::{fold, SchemaColumn};
use crate::column::Nullability;

impl Analyzer<'_> {
    pub(super) fn declared_nullability(&self, resolved: &Resolved<'_, '_>) -> Nullability {
        let (table, column) = (&*resolved.table, &*resolved.column);
        match &resolved.found {
            ColumnRef::Schema(_) if self.checked_non_null(table, &[column]) => Nullability::NonNull,
            ColumnRef::Schema(SchemaColumn {
                not_null: false,
                generated: Some(expr),
                ..
            }) => {
                let scope = Scope::from(vec![Source::named(table.to_string(), table.to_string())]);
                self.nullability(expr, &scope, &Facts::default())
            }
            found => found.nullability(),
        }
    }

    pub(super) fn null_extended(&self, from: &[TableWithJoins]) -> Vec<String> {
        self.outer_joins(from).0
    }

    pub(super) fn outer_joins(&self, from: &[TableWithJoins]) -> (Vec<String>, Vec<Matched>) {
        let mut extended = (Vec::new(), Vec::new());
        for table in from {
            self.group(table, &mut extended);
        }
        extended
    }

    fn group<'f>(
        &self,
        table: &'f TableWithJoins,
        extended: &mut (Vec<String>, Vec<Matched>),
    ) -> Vec<(String, Option<&'f TableFactor>)> {
        let mut left = self.factor_references(&table.relation, extended);
        for join in &table.joins {
            let right = self.factor_references(&join.relation, extended);
            let extend = |inner: &[(String, Option<&TableFactor>)],
                          outer: &[(String, Option<&TableFactor>)],
                          extended: &mut (Vec<String>, Vec<Matched>)| {
                let found = self.joins_a_reference(inner, outer, join, &extended.0);
                if let Some((key, always)) = found {
                    if always {
                        return;
                    }
                    extended.1.push((outer[0].0.clone(), key));
                }
                extended
                    .0
                    .extend(outer.iter().map(|(reference, _)| reference.clone()));
            };
            match &join.join_operator {
                JoinOperator::Left(_) | JoinOperator::LeftOuter(_) | JoinOperator::OuterApply
                    if !always_matches(join, self.dialect) =>
                {
                    extend(&left, &right, extended);
                }
                JoinOperator::Right(_) | JoinOperator::RightOuter(_) => {
                    extend(&right, &left, extended);
                }
                JoinOperator::FullOuter(_) => {
                    extended
                        .0
                        .extend(left.iter().map(|(reference, _)| reference.clone()));
                    extended
                        .0
                        .extend(right.iter().map(|(reference, _)| reference.clone()));
                }
                _ => {}
            }
            left.extend(right);
        }
        left
    }

    fn factor_references<'f>(
        &self,
        factor: &'f TableFactor,
        extended: &mut (Vec<String>, Vec<Matched>),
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
                || self.nullability(outer_expr, scope, facts) != Nullability::NonNull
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

fn always_matches(join: &Join, dialect: SqlDialect) -> bool {
    let unconditional = match &join.join_operator {
        JoinOperator::Left(constraint) | JoinOperator::LeftOuter(constraint) => {
            matches!(constraint, JoinConstraint::On(on) if is_true(on))
        }
        other => matches!(other, JoinOperator::OuterApply),
    };
    unconditional
        && matches!(&join.relation, TableFactor::Derived { subquery, .. } if returns_one_row(subquery, dialect))
}

fn is_true(expr: &Expr) -> bool {
    match expr {
        Expr::Nested(inner) => is_true(inner),
        Expr::Value(value) => matches!(value.value, Value::Boolean(true)),
        _ => false,
    }
}

fn any_nullable(parts: impl IntoIterator<Item = Nullability>) -> Nullability {
    let mut result = Nullability::NonNull;
    for part in parts {
        match part {
            Nullability::Nullable => return Nullability::Nullable,
            Nullability::Unknown => result = Nullability::Unknown,
            Nullability::NonNull => {}
        }
    }
    result
}

fn all_nullable(parts: impl IntoIterator<Item = Nullability>) -> Nullability {
    let mut result = Nullability::Nullable;
    for part in parts {
        match part {
            Nullability::NonNull => return Nullability::NonNull,
            Nullability::Unknown => result = Nullability::Unknown,
            Nullability::Nullable => {}
        }
    }
    result
}

fn may_be_empty(func: &sqlparser::ast::Function, facts: &Facts) -> bool {
    let no_rows = match &func.over {
        Some(sqlparser::ast::WindowType::WindowSpec(spec)) => spec.window_frame.is_some(),
        Some(_) => true,
        None => !facts.grouped,
    };
    no_rows || func.filter.is_some()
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

fn aggregates(select: &Select, dialect: SqlDialect) -> bool {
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
            let scalar_min_max =
                dialect != DUCKDB && matches!(name.as_str(), "MIN" | "MAX") && args.len() >= 2;
            let mysql_any_value = matches!(dialect, SqlDialect::MySql(_)) && name == "ANY_VALUE";
            (func.over.is_none()
                && !scalar_min_max
                && !mysql_any_value
                && (matches!(name.as_str(), "COUNT" | "REGR_COUNT")
                    || lookup(&name).is_some_and(super::registry::FunctionInfo::is_aggregate)
                    || aggregates_by_rule(&name, dialect)))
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
    let sqlparser::ast::GroupByExpr::Expressions(by, modifiers) = &select.group_by else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for expr in by {
        match expr {
            Expr::Rollup(sets) | Expr::Cube(sets) | Expr::GroupingSets(sets) => {
                found.extend(sets.iter().flatten());
            }
            other if !modifiers.is_empty() => found.push(other),
            _ => {}
        }
    }
    found
}

fn is_grouped(select: &Select) -> bool {
    match &select.group_by {
        sqlparser::ast::GroupByExpr::Expressions(by, modifiers) if modifiers.is_empty() => {
            let aggregate_all = |expr: &Expr| {
                matches!(expr, Expr::Tuple(items) if items.is_empty())
                    || matches!(
                        expr,
                        Expr::Rollup(_) | Expr::Cube(_) | Expr::GroupingSets(_)
                    )
            };
            !by.is_empty() && !by.iter().any(aggregate_all)
        }
        _ => false,
    }
}

fn returns_one_row(query: &Query, dialect: SqlDialect) -> bool {
    let SetExpr::Select(select) = query.body.as_ref() else {
        return false;
    };
    if select.having.is_some() || query.limit_clause.is_some() {
        return false;
    }
    let ungrouped = !is_grouped(select);
    ungrouped
        && (aggregates(select, dialect) || (select.from.is_empty() && select.selection.is_none()))
}

impl<'a> Analyzer<'a> {
    pub(super) fn select_facts(&self, select: &Select, scope: &Scope) -> Facts {
        let mut facts = self.facts.clone();
        facts.without(|reference| scope.reads(reference));
        let (extended, matched) = self.outer_joins(&select.from);
        facts.join(extended);
        facts.join_matched(matched);
        facts.grouped = is_grouped(select);
        facts.one_group = !facts.grouped && aggregates(select, self.dialect);
        for expr in rolled_up(select) {
            match self.locate_column(expr, scope) {
                Some((reference, _, column)) => {
                    facts.roll_up(reference, column);
                }
                None => {
                    Rc::make_mut(&mut facts.rolled_up_exprs).insert(ExprKey::of(expr));
                }
            }
        }
        self.narrow_select(select, scope, &facts)
    }

    pub(super) fn column_key(&self, name: &str) -> String {
        fold(&Ident::with_quote('"', name), self.dialect)
    }

    #[recursive::recursive]
    pub(super) fn nullability(&self, expr: &Expr, scope: &Scope, facts: &Facts) -> Nullability {
        if let Some(known) = self.known_nullability(expr, facts) {
            return known;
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
                Nullability::Nullable
            }
            Expr::Convert {
                expr: inner,
                is_try: false,
                data_type,
                ..
            } => match data_type {
                Some(data_type) if self.mysql_cast_can_fail(inner, data_type, scope) => {
                    Nullability::Nullable
                }
                _ => of(inner),
            },
            Expr::Cast {
                expr: inner,
                kind,
                data_type,
                ..
            } => match kind {
                CastKind::TryCast | CastKind::SafeCast => Nullability::Nullable,
                _ if self.mysql_cast_can_fail(inner, data_type, scope) => Nullability::Nullable,
                _ => of(inner),
            },
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => {
                self.column_nullability(expr, scope, facts)
            }
            Expr::Value(value) => match &value.value {
                Value::Null => Nullability::Nullable,
                Value::Placeholder(text) if PSYCOPG.contains(&text.as_str()) => {
                    self.param_nulls.set(true);
                    Nullability::Nullable
                }
                Value::Placeholder(text) if BOUND.contains(&text.as_str()) => Nullability::NonNull,
                Value::Placeholder(_) => Nullability::Unknown,
                _ => Nullability::NonNull,
            },
            Expr::TypedString(_)
            | Expr::Interval(_)
            | Expr::Array(_)
            | Expr::Tuple(_)
            | Expr::Dictionary(_)
            | Expr::Exists { .. }
            | Expr::IsNull(_)
            | Expr::IsNotNull(_)
            | Expr::IsTrue(_)
            | Expr::IsNotTrue(_)
            | Expr::IsFalse(_)
            | Expr::IsNotFalse(_)
            | Expr::IsUnknown(_)
            | Expr::IsNotUnknown(_)
            | Expr::IsDistinctFrom(..)
            | Expr::IsNotDistinctFrom(..) => Nullability::NonNull,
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
                    Ok(Some(columns)) => {
                        any_nullable(columns.iter().map(|column| column.nullability))
                    }
                    _ => Nullability::Unknown,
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
                if returns_one_row(query, self.dialect)
                    || self.finds_its_reference(query, scope, facts)
                {
                    self.subquery_column(query, scope)
                } else {
                    Nullability::Nullable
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
            _ => Nullability::Unknown,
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
            && self.declared_nullability(&resolved) == Nullability::NonNull
        {
            return false;
        }
        let (reference, column) = (&*resolved.reference, &*resolved.column);
        let null = |facts: &Facts| {
            facts.is_null(reference, column) && !facts.is_non_null(reference, column)
        };
        null(facts) || (!facts.cases.is_empty() && facts.cases().all(|case| null(&case)))
    }

    fn column_nullability(&self, expr: &Expr, scope: &Scope, facts: &Facts) -> Nullability {
        let Some(resolved) = self.resolve_reference(expr, scope) else {
            return self.unresolved_nullability(expr, scope);
        };
        let declared = self.declared_nullability(&resolved);
        let (reference, table, column) =
            (&*resolved.reference, &*resolved.table, &*resolved.column);
        let nullability = facts.column(reference, column, declared);
        if nullability == Nullability::NonNull
            || facts.column(reference, column, Nullability::NonNull) != Nullability::NonNull
        {
            return nullability;
        }
        let mut columns: Vec<&str> = facts.null_columns(reference).collect();
        if columns.is_empty() {
            return nullability;
        }
        columns.push(column);
        if self.checked_non_null(table, &columns) {
            Nullability::NonNull
        } else {
            nullability
        }
    }

    fn unresolved_nullability(&self, expr: &Expr, scope: &Scope) -> Nullability {
        match expr {
            Expr::CompoundIdentifier(parts) if self.field_path(parts, scope).is_some() => {
                Nullability::Nullable
            }
            Expr::Identifier(ident) => match self.bare_call(ident, scope) {
                Some(_) => Nullability::NonNull,
                None => Nullability::Unknown,
            },
            _ => Nullability::Unknown,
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
            if facts.column(&reference, &column, Nullability::NonNull) != Nullability::NonNull {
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

    fn operand_nullability(&self, expr: &Expr, scope: &Scope, facts: &Facts) -> Nullability {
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

    fn known_nullability(&self, expr: &Expr, facts: &Facts) -> Option<Nullability> {
        if !facts.knows_exprs() {
            return None;
        }
        self.keyed_nullability(expr, ExprKey::of(expr), facts)
    }

    fn keyed_nullability(&self, expr: &Expr, key: ExprKey, facts: &Facts) -> Option<Nullability> {
        let known = if facts.non_null_exprs.contains(&key) {
            Nullability::NonNull
        } else if facts.rolled_up_exprs.contains(&key) {
            Nullability::Nullable
        } else {
            return None;
        };
        if has_placeholder(expr) {
            self.param_nulls.set(true);
        }
        Some(known)
    }

    fn binary_nullability(
        &self,
        operation: Operation<'_>,
        scope: &Scope,
        facts: &Facts,
    ) -> Nullability {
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
    fn spine_nullability(
        &self,
        spine: &[Operation<'_>],
        levels: &[Level],
        at: usize,
        scope: &Scope,
        facts: &Facts,
    ) -> Nullability {
        use BinaryOperator::*;
        let (node, left, op, right) = spine[at];
        if at > 0 {
            let known = levels
                .get(at)
                .and_then(|level| level.key)
                .and_then(|key| self.keyed_nullability(node, key, facts));
            if let Some(known) = known {
                return known;
            }
            if self
                .json_extract(node, scope)
                .is_some_and(|value| !value.missing)
            {
                return self.nullability(left, scope, facts);
            }
        }
        let of = |inner: &Expr| match spine.get(at + 1) {
            Some(child) if std::ptr::eq(inner, child.0) => {
                self.spine_nullability(spine, levels, at + 1, scope, facts)
            }
            _ => self.operand_nullability(inner, scope, facts),
        };
        let typed = |operand: &Expr| Ok(self.operand_typed(spine, levels, at, operand, scope));
        if matches!(self.dialect, SqlDialect::MySql(_))
            && matches!(op, Plus | Minus)
            && [left, right]
                .iter()
                .any(|side| matches!(side, Expr::Interval(_)))
        {
            return Nullability::Nullable;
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
                RuleNullability::Nullable => Nullability::Nullable,
                RuleNullability::NonNull => Nullability::NonNull,
                RuleNullability::ShortCircuit => {
                    let left_nullability = of(left);
                    if *op != And && left_nullability != Nullability::NonNull {
                        return any_nullable([left_nullability, of(right)]);
                    }
                    let Some(known) = self.stashed_known(spine, levels, at, scope, facts) else {
                        let cases = self.left_cases(spine, levels, at, *op == And, scope);
                        let right_nullability =
                            self.nullability(right, scope, &facts.with(merge(cases)));
                        return any_nullable([left_nullability, right_nullability]);
                    };
                    let right_nullability = self.nullability(right, scope, &known);
                    levels[at].known.set(Some(known));
                    any_nullable([left_nullability, right_nullability])
                }
                RuleNullability::NonzeroDivisor if !is_nonzero_number(right) => {
                    Nullability::Nullable
                }
                RuleNullability::NonzeroDivisor => any_nullable([of(left), of(right)]),
            };
        }
        any_nullable([of(left), of(right)])
    }

    fn stashed_known(
        &self,
        spine: &[Operation<'_>],
        levels: &[Level],
        at: usize,
        scope: &Scope,
        facts: &Facts,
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
    ) -> Nullability {
        let of = |inner: &Expr| self.nullability(inner, scope, facts);
        let by_pattern = matches!(self.dialect, SqlDialect::Postgres(_))
            && from.is_some_and(|from| {
                !matches!(self.expr(from, scope), Ok(typed) if python_kind(&typed) == Some("int"))
            });
        let missed = if by_pattern {
            Nullability::Nullable
        } else {
            Nullability::NonNull
        };
        any_nullable(
            std::iter::once(of(inner))
                .chain([missed])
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
    ) -> Nullability {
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
                AccessExpr::Subscript(Subscript::Index { .. }) => Nullability::Nullable,
                AccessExpr::Subscript(Subscript::Slice {
                    lower_bound,
                    upper_bound,
                    ..
                }) if self.dialect == DUCKDB => {
                    let bounds = lower_bound.iter().chain(upper_bound);
                    let bounds = bounds.map(|bound| self.nullability(bound, scope, facts));
                    any_nullable(bounds.chain([result]))
                }
                AccessExpr::Subscript(Subscript::Slice { .. }) => result,
                AccessExpr::Dot(_) => Nullability::Nullable,
            };
        }
        result
    }

    fn element_nullability(&self, set: &Expr, scope: &Scope, facts: &Facts) -> Nullability {
        match set {
            Expr::Nested(inner) => self.element_nullability(inner, scope, facts),
            Expr::Array(array) => any_nullable(
                array
                    .elem
                    .iter()
                    .map(|elem| self.nullability(elem, scope, facts)),
            ),
            Expr::Subquery(query) => self.subquery_column(query, scope),
            _ => Nullability::Nullable,
        }
    }

    fn subquery_column(&self, query: &Query, scope: &Scope) -> Nullability {
        let columns = self.subquery_columns(query, scope, Reporting::Silent);
        first_column(&columns)
            .ok()
            .flatten()
            .map_or(Nullability::Unknown, |col| col.nullability)
    }

    fn case_nullability(
        &self,
        operand: Option<&Expr>,
        conditions: &[sqlparser::ast::CaseWhen],
        else_result: Option<&Expr>,
        scope: &Scope,
        facts: &Facts,
    ) -> Nullability {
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
            results.push(else_result.map_or(Nullability::Nullable, |expr| {
                self.branch_nullability(expr, scope, &skipped)
            }));
        }
        any_nullable(results)
    }

    fn branch_nullability(&self, result: &Expr, scope: &Scope, facts: &Facts) -> Nullability {
        let nullability = self.nullability(result, scope, facts);
        let checked = self.checked(vec![Learned::default()], scope, facts);
        if nullability == Nullability::NonNull || checked.len() < 2 {
            return nullability;
        }
        let arms = checked
            .into_iter()
            .map(|arm| facts.with(arm))
            .filter(|arm| !arm.contradicts());
        let mut arms = arms.peekable();
        if arms.peek().is_some()
            && arms.all(|arm| self.nullability(result, scope, &arm) == Nullability::NonNull)
        {
            Nullability::NonNull
        } else {
            nullability
        }
    }

    fn strict_by_rule(&self, name: &str, args: &[&Expr], scope: &Scope) -> bool {
        matches!(
            self.function_rule(name, args, scope),
            Ok(Some((rule, _))) if rule.nullability == FunctionNullability::Strict
        )
    }

    fn function_nullability(
        &self,
        func: &sqlparser::ast::Function,
        scope: &Scope,
        facts: &Facts,
    ) -> Nullability {
        let name = function_name(func);
        if facts.lockstep && self.is_set_returning(func) {
            return Nullability::Nullable;
        }
        let info = lookup(&name);
        let args = positional_args(&func.args);
        let all_positional = arg_list(&func.args).len() == args.len();
        let of = |inner: &Expr| self.nullability(inner, scope, facts);
        let first = || args.first().map_or(Nullability::Unknown, |arg| of(arg));
        let postgres = matches!(self.dialect, SqlDialect::Postgres(_));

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
                    FunctionNullability::NonNull => return Nullability::NonNull,
                    FunctionNullability::Nullable => return Nullability::Nullable,
                    FunctionNullability::AllArguments
                        if self.coalesces_checked_group(&args, scope, facts) =>
                    {
                        return Nullability::NonNull;
                    }
                    FunctionNullability::AllArguments => {
                        return all_nullable(args.iter().map(|arg| of(arg)));
                    }
                    FunctionNullability::Group | FunctionNullability::Rows => {
                        let rows = facts.every_row();
                        let valued = rule.nullability == FunctionNullability::Rows;
                        let of = |arg: &&Expr| self.nullability(arg, scope, &rows);
                        return match (may_be_empty(func, facts), valued) {
                            (true, _) => Nullability::Nullable,
                            (false, true) => Nullability::NonNull,
                            (false, false) => any_nullable(args.iter().map(of)),
                        };
                    }
                    FunctionNullability::Leading(k) => {
                        return any_nullable(args.iter().take(k).map(|arg| of(arg)));
                    }
                    _ => {}
                }
            }
        }
        if name == "ARRAY" && matches!(func.args, FunctionArguments::Subquery(_)) {
            return Nullability::NonNull;
        }
        if matches!(self.dialect, SqlDialect::MySql(_))
            && matches!(name.as_str(), "BIT_AND" | "BIT_OR" | "BIT_XOR")
        {
            return Nullability::NonNull;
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
            return Nullability::NonNull;
        }
        if matches!(name.as_str(), "MIN" | "MAX") && args.len() >= 2 {
            return any_nullable(args.iter().map(|arg| of(arg)));
        }
        if matches!(self.dialect, SqlDialect::MySql(_)) && name == "ANY_VALUE" && !facts.one_group {
            let rows = facts.ungrouped_rows();
            return args.first().map_or(Nullability::Unknown, |arg| {
                self.nullability(arg, scope, &rows)
            });
        }
        let behavior = info.map_or(Behavior::Scalar, |info| info.behavior);
        if behavior != Behavior::Scalar {
            if behavior == Behavior::NullOnFewRows {
                return Nullability::Nullable;
            }
            let arg = if behavior == Behavior::AlwaysValued {
                Nullability::NonNull
            } else {
                let rows = facts.ungrouped_rows();
                args.first().map_or(Nullability::Unknown, |arg| {
                    self.nullability(arg, scope, &rows)
                })
            };
            return if may_be_empty(func, facts) {
                Nullability::Nullable
            } else {
                arg
            };
        }
        if name == "CURRENT_SETTING" && args.len() == 2 {
            return Nullability::Nullable;
        }
        if name == "STRING_TO_TABLE" && args.len() == 3 {
            return Nullability::Nullable;
        }
        match name.as_str() {
            "NVL" if self.coalesces_checked_group(&args, scope, facts) => Nullability::NonNull,
            "NVL" => all_nullable(args.iter().map(|arg| of(arg))),
            "IF" | "IIF" | "NVL2" if args.len() == 3 => any_nullable([of(args[1]), of(args[2])]),
            "LAG" | "LEAD" => match args.as_slice() {
                [value, _, default] => any_nullable([of(value), of(default)]),
                _ => Nullability::Nullable,
            },
            "MOD" if !postgres && args.get(1).is_some_and(|d| is_nonzero_number(d)) => {
                any_nullable(args.iter().map(|arg| of(arg)))
            }
            "MOD" if !postgres => Nullability::Nullable,
            "FIRST_VALUE" | "LAST_VALUE" if frame_holds_current_row(func.over.as_ref()) => first(),
            "FIRST_VALUE" | "LAST_VALUE" => Nullability::Nullable,
            "DATE" | "TIME" | "DATETIME" | "JULIANDAY" | "UNIXEPOCH"
                if self.dialect == SqlDialect::Sqlite =>
            {
                match args.as_slice() {
                    [] => Nullability::NonNull,
                    [time] if is_now(time) => Nullability::NonNull,
                    _ => Nullability::Nullable,
                }
            }
            _ if all_positional
                && (typed_by_rule(&name, self.dialect, self.schema.server())
                    || self.strict_by_rule(&name, &args, scope)) =>
            {
                any_nullable(args.iter().map(|arg| of(arg)))
            }
            _ => match self
                .schema
                .function_strict(&table_key(&func.name, self.dialect), args.len())
            {
                Some(true) => any_nullable(args.iter().map(|arg| of(arg))),
                Some(false) => Nullability::Nullable,
                None => Nullability::Unknown,
            },
        }
    }
}

#[derive(Default)]
struct Level {
    typed: OnceCell<Typed>,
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
