use std::ops::ControlFlow;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{
    visit_expressions_mut, Expr, Function, GroupByExpr, Ident, Query, Select, SelectItem,
    SelectItemQualifiedWildcardKind, TableWithJoins, UnaryOperator, Value, Visit, Visitor,
};

use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::functions::{arg_list, function_name, is_aggregate_call};
use super::inference::aggregate;
use super::misplaced_calls::any_call;
use super::names::{column_name, object_name, table_key};
use super::query::names_result_column;
use super::sources::{any_merging_join, Scope, Source};
use crate::catalog::{fold, Aggregates, SchemaColumn};
use crate::diagnostics::Rule;
use crate::signatures::signatures;

impl Analyzer<'_> {
    pub(super) fn is_aggregate(&self, call: &Expr) -> bool {
        is_aggregate_call(call, self.dialect)
            || matches!(call, Expr::Function(func)
                if func.over.is_none() && self.defines_aggregate(func))
    }

    pub(super) fn defines_aggregate(&self, func: &Function) -> bool {
        self.schema_aggregates(func) == Aggregates::Always
    }

    fn schema_aggregates(&self, func: &Function) -> Aggregates {
        let args = arg_list(&func.args).len();
        let defined = self
            .schema
            .overloads(&table_key(&func.name, self.dialect), args)
            .aggregates;
        let builtin = || signatures(self.dialect, &self.builtin_name(&func.name));
        match defined {
            Aggregates::Always if builtin().iter().any(|s| s.accepts(args)) => Aggregates::Maybe,
            _ => defined,
        }
    }

    pub(super) fn is_undecided_aggregate(&self, func: &Function) -> bool {
        self.schema_aggregates(func) == Aggregates::Maybe
            && aggregate(&function_name(func), self.dialect).is_none()
    }

    pub(super) fn has_aggregate(&self, expr: &Expr) -> bool {
        any_call(expr, |call, _| self.is_aggregate(call))
    }

    pub(super) fn check_grouping(&self, select: &Select, scope: &Scope) {
        let Some(grouped) = self.grouped(select, scope) else {
            return;
        };
        for item in &select.projection {
            match item {
                SelectItem::Wildcard(_) if any_merging_join(&select.from) => {
                    self.check_merged_star(&grouped, &select.from, scope);
                }
                SelectItem::Wildcard(_) => self.check_star(&grouped, None, scope),
                SelectItem::QualifiedWildcard(
                    SelectItemQualifiedWildcardKind::ObjectName(name),
                    _,
                ) if self.outer_star(&object_name(name), scope).is_none() => {
                    self.check_star(&grouped, Some(&object_name(name)), scope);
                }
                _ => {}
            }
            if let SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } = item {
                if !grouped.items.contains(&(item as *const SelectItem)) {
                    self.check_ungrouped(expr, &grouped, scope);
                }
            }
        }
        if let Some(having) = &select.having {
            self.check_ungrouped(having, &grouped, scope);
        }
    }

    pub(super) fn check_order_grouping(&self, select: &Select, keys: &[&Expr], scope: &Scope) {
        let Some(grouped) = self.grouped(select, scope) else {
            return;
        };
        let mut selected = FxHashSet::default();
        let mut outputs = FxHashSet::default();
        for item in &select.projection {
            if let SelectItem::UnnamedExpr(expr) = item {
                outputs.insert(column_name(expr).to_lowercase());
            }
            if let SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } = item {
                selected.insert(self.expression_key(expr, scope));
            }
        }
        for key in keys {
            let output = matches!(key, Expr::Identifier(name) if outputs.contains(&name.value.to_lowercase()));
            if !output
                && !names_result_column(key, select)
                && !selected.contains(&self.expression_key(key, scope))
            {
                self.check_ungrouped(key, &grouped, scope);
            }
        }
    }

    fn expression_key(&self, expr: &Expr, scope: &Scope) -> String {
        let mut key = expr.clone();
        let _ = visit_expressions_mut(&mut key, |part| {
            if let Some(found) = self.resolve_reference(part, scope) {
                let name = Ident::new(format!("{}.{}", found.reference, found.column));
                *part = Expr::Identifier(name);
            }
            ControlFlow::<()>::Continue(())
        });
        key.to_string().to_lowercase()
    }

    fn check_ungrouped(&self, expr: &Expr, grouped: &Grouped, scope: &Scope) {
        let _ = expr.visit(&mut Ungrouped {
            analyzer: self,
            scope,
            grouped,
            skipping: Vec::new(),
            queries: 0,
        });
    }

    fn grouped(&self, select: &Select, scope: &Scope) -> Option<Grouped> {
        if !self.diag.enabled()
            || !matches!(self.dialect, SqlDialect::Postgres(_))
            || !self.judges_names()
        {
            return None;
        }
        let GroupByExpr::Expressions(keys, _) = &select.group_by else {
            return None;
        };
        let items: Vec<&Expr> = select
            .projection
            .iter()
            .filter_map(|item| match item {
                SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } => {
                    Some(expr)
                }
                _ => None,
            })
            .collect();
        if keys.is_empty()
            && select.having.is_none()
            && !items.iter().any(|expr| self.has_aggregate(expr))
        {
            return None;
        }
        let keys = grouping_keys(keys);
        let wildcard = select.projection.iter().any(|item| {
            matches!(
                item,
                SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(..)
            )
        });
        if !wildcard
            && keys.iter().any(|key| {
                position(key, self.dialect).is_some_and(|n| {
                    !usize::try_from(n).is_ok_and(|n| (1..=select.projection.len()).contains(&n))
                })
            })
        {
            return None;
        }
        let mut grouped = Grouped::default();
        for key in &keys {
            match position(key, self.dialect) {
                Some(n) => {
                    let item = usize::try_from(n)
                        .ok()
                        .and_then(|n| select.projection.get(n.wrapping_sub(1)));
                    if let Some(item) = item {
                        self.group_item(&mut grouped, item, scope);
                    }
                }
                None => match self.resolve_reference(key, scope) {
                    Some(found) => {
                        grouped
                            .columns
                            .entry(found.reference.into_owned())
                            .or_default()
                            .insert(found.column.into_owned());
                    }
                    None => {
                        if let Expr::Identifier(alias) = key {
                            for item in select.projection.iter().filter(|item| {
                                matches!(item, SelectItem::ExprWithAlias { alias: a, .. } if a.value.eq_ignore_ascii_case(&alias.value))
                            }) {
                                self.group_item(&mut grouped, item, scope);
                            }
                        }
                        grouped.expressions.insert(self.expression_key(key, scope));
                    }
                },
            }
        }
        Some(grouped)
    }

    fn group_item(&self, grouped: &mut Grouped, item: &SelectItem, scope: &Scope) {
        grouped.items.insert(item as *const SelectItem);
        let (SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. }) = item else {
            return;
        };
        match self.resolve_reference(expr, scope) {
            Some(found) => {
                grouped
                    .columns
                    .entry(found.reference.into_owned())
                    .or_default()
                    .insert(found.column.into_owned());
            }
            None => {
                grouped.expressions.insert(self.expression_key(expr, scope));
            }
        }
    }

    fn check_star(&self, grouped: &Grouped, reference: Option<&str>, scope: &Scope) {
        for Source {
            reference, table, ..
        } in scope.star_sources(reference)
        {
            let Some(table) = table.named() else {
                continue;
            };
            let names: Vec<&str> = match self.virtual_columns(table) {
                Some(columns) => columns.iter().map(|column| column.name.as_str()).collect(),
                None => {
                    let columns = self.schema.table(table).unwrap_or_default();
                    if Self::groups_primary_key(grouped, &reference, columns) {
                        continue;
                    }
                    columns
                        .iter()
                        .filter(|column| !column.invisible)
                        .map(|column| column.name.as_str())
                        .collect()
                }
            };
            for column in names {
                if !grouped.covers(&reference, column) {
                    self.record_ungrouped(&reference, column);
                }
            }
        }
    }

    fn check_merged_star(&self, grouped: &Grouped, from: &[TableWithJoins], scope: &Scope) {
        let references = self.merged_star_references(from, scope).unwrap_or_default();
        let named = references.into_iter().filter_map(|(reference, column)| {
            let table = scope.find(&reference)?.table.named()?;
            Some((table, reference, column))
        });
        for (table, reference, column) in named {
            let columns = match self.virtual_columns(table) {
                Some(_) => &[][..],
                None => self.schema.table(table).unwrap_or_default(),
            };
            if !grouped.covers(&reference, &column)
                && !Self::groups_primary_key(grouped, &reference, columns)
            {
                self.record_ungrouped(&reference, &column);
            }
        }
    }

    fn record_ungrouped(&self, reference: &str, column: &str) {
        let reference = Some(reference)
            .filter(|reference| !reference.is_empty())
            .unwrap_or("unnamed_subquery");
        self.diag.record(
            Rule::UngroupedColumn,
            format!(
                "column `{reference}.{column}` must appear in GROUP BY or be used in an aggregate function"
            ),
        );
    }

    fn groups_primary_key(grouped: &Grouped, reference: &str, columns: &[SchemaColumn]) -> bool {
        let mut key = columns
            .iter()
            .filter(|column| column.primary_key)
            .peekable();
        key.peek().is_some() && key.all(|column| grouped.covers(reference, &column.name))
    }
}

impl Grouped {
    fn covers(&self, reference: &str, column: &str) -> bool {
        self.columns
            .get(reference)
            .is_some_and(|columns| columns.contains(column))
    }
}

#[derive(Default)]
struct Grouped {
    columns: FxHashMap<String, FxHashSet<String>>,
    expressions: FxHashSet<String>,
    items: FxHashSet<*const SelectItem>,
}

struct Ungrouped<'a, 's> {
    analyzer: &'a Analyzer<'s>,
    scope: &'a Scope,
    grouped: &'a Grouped,
    skipping: Vec<*const Expr>,
    queries: usize,
}

impl Visitor for Ungrouped<'_, '_> {
    type Break = ();

    fn pre_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        self.queries += 1;
        ControlFlow::Continue(())
    }

    fn post_visit_query(&mut self, _query: &Query) -> ControlFlow<()> {
        self.queries -= 1;
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if !self.skipping.is_empty() || self.queries > 0 {
            return ControlFlow::Continue(());
        }
        let skip = matches!(expr, Expr::Function(func) if func.over.is_some() || self.analyzer.is_aggregate(expr) || self.analyzer.is_undecided_aggregate(func))
            || (!self.grouped.expressions.is_empty()
                && self
                    .grouped
                    .expressions
                    .contains(&self.analyzer.expression_key(expr, self.scope)));
        if skip {
            self.skipping.push(expr as *const Expr);
            return ControlFlow::Continue(());
        }
        if !matches!(expr, Expr::Identifier(_) | Expr::CompoundIdentifier(_)) {
            return ControlFlow::Continue(());
        }
        let Some(found) = self.analyzer.resolve_reference(expr, self.scope) else {
            if let (Expr::Identifier(ident), Some(table)) =
                (expr, self.analyzer.whole_row_table(expr, self.scope))
            {
                let reference = fold(ident, self.analyzer.dialect);
                let columns = self.analyzer.schema.table(table).unwrap_or_default();
                if !Analyzer::groups_primary_key(self.grouped, &reference, columns) {
                    self.analyzer.record_ungrouped(&reference, "*");
                }
            }
            return ControlFlow::Continue(());
        };
        let (reference, table, column) = (&*found.reference, &*found.table, &*found.column);
        let read = self.scope.reads(reference);
        let columns = match self.analyzer.virtual_columns(table) {
            Some(_) => Some(&[][..]),
            None => self.analyzer.schema.table(table),
        };
        let Some(columns) = columns.filter(|_| read) else {
            return ControlFlow::Continue(());
        };
        if !self.grouped.covers(reference, column)
            && !Analyzer::groups_primary_key(self.grouped, reference, columns)
        {
            self.analyzer.record_ungrouped(reference, column);
        }
        ControlFlow::Continue(())
    }

    fn post_visit_expr(&mut self, left: &Expr) -> ControlFlow<()> {
        self.skipping.pop_if(|skipped| std::ptr::eq(*skipped, left));
        ControlFlow::Continue(())
    }
}

pub(super) fn grouping_keys(keys: &[Expr]) -> Vec<&Expr> {
    keys.iter()
        .flat_map(|key| match key {
            Expr::Rollup(sets) | Expr::Cube(sets) | Expr::GroupingSets(sets) => {
                sets.iter().flatten().collect()
            }
            Expr::Tuple(exprs) => exprs.iter().collect(),
            key => vec![key],
        })
        .collect()
}

pub(super) fn position(key: &Expr, dialect: SqlDialect) -> Option<i64> {
    match key {
        Expr::Value(value) => match &value.value {
            Value::Number(n, _) if dialect == SqlDialect::Other("duckdb") => n.parse().ok(),
            Value::Number(n, _) => n.parse::<i32>().ok().map(i64::from),
            _ => None,
        },
        Expr::Nested(expr) => position(expr, dialect),
        Expr::UnaryOp {
            op: UnaryOperator::Minus,
            expr,
        } => position(expr, dialect).map(|n| -n),
        Expr::UnaryOp {
            op: UnaryOperator::Plus,
            expr,
        } if dialect == SqlDialect::Sqlite => position(expr, dialect),
        _ => None,
    }
}
