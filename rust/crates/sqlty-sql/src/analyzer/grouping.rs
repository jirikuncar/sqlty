use std::ops::ControlFlow;

use rustc_hash::{FxHashMap, FxHashSet};
use sqlparser::ast::{
    Expr, GroupByExpr, Query, Select, SelectItem, SelectItemQualifiedWildcardKind, TableWithJoins,
    Visit, Visitor,
};

use super::aliases::Named;
use super::dialect::SqlDialect;
use super::functions::{function_name, positional_args};
use super::names::object_name;
use super::query::Analyzer;
use super::registry::lookup;
use super::scope::{any_merging_join, Scope, Source};
use crate::catalog::{fold, SchemaColumn};
use crate::diagnostics::Rule;

impl Analyzer<'_> {
    pub(super) fn check_grouping(&self, select: &Select, scope: &Scope) {
        if !self.diag.enabled() || self.dialect != SqlDialect::Postgres || !self.judges_names() {
            return;
        }
        let GroupByExpr::Expressions(keys, _) = &select.group_by else {
            return;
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
        if keys.is_empty() && !items.iter().any(|expr| has_aggregate(expr)) {
            return;
        }
        let keys = grouping_keys(keys);
        let wildcard = select.projection.iter().any(|item| {
            matches!(
                item,
                SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(..)
            )
        });
        if keys.iter().any(|key| {
            super::query::position(key, self.dialect).is_some_and(|n| {
                wildcard
                    || !usize::try_from(n).is_ok_and(|n| (1..=select.projection.len()).contains(&n))
            })
        }) {
            return;
        }
        let mut grouped = Grouped::default();
        for key in &keys {
            match super::query::position(key, self.dialect) {
                Some(n) => {
                    let item = usize::try_from(n)
                        .ok()
                        .and_then(|n| select.projection.get(n.wrapping_sub(1)));
                    if let Some(item) = item {
                        grouped.items.insert(item as *const SelectItem);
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
                            grouped.items.extend(select.projection.iter().filter_map(|item| {
                                matches!(item, SelectItem::ExprWithAlias { alias: a, .. } if a.value.eq_ignore_ascii_case(&alias.value))
                                    .then_some(item as *const SelectItem)
                            }));
                        }
                        grouped.expressions.insert(key.to_string());
                    }
                },
            }
        }
        for item in &select.projection {
            let star = match item {
                SelectItem::Wildcard(_) if any_merging_join(&select.from) => {
                    self.check_merged_star(&grouped, &select.from, scope);
                    continue;
                }
                SelectItem::Wildcard(_) => Some(None),
                SelectItem::QualifiedWildcard(
                    SelectItemQualifiedWildcardKind::ObjectName(name),
                    _,
                ) => Some(Some(object_name(name))),
                _ => None,
            };
            if let Some(reference) = star {
                self.check_star(&grouped, reference.as_deref(), scope);
                continue;
            }
            let (SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. }) = item
            else {
                continue;
            };
            if grouped.items.contains(&(item as *const SelectItem)) {
                continue;
            }
            let mut visitor = Ungrouped {
                analyzer: self,
                scope,
                grouped: &grouped,
                skipping: Vec::new(),
                queries: 0,
            };
            let _ = expr.visit(&mut visitor);
        }
    }

    fn check_star(&self, grouped: &Grouped, reference: Option<&str>, scope: &Scope) {
        for Source {
            reference, table, ..
        } in Self::star_sources(reference, scope)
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
        for (reference, column) in self.merged_star_references(from, scope).unwrap_or_default() {
            let Some(source) = scope.find(&reference) else {
                continue;
            };
            let Some(table) = source.table.named() else {
                continue;
            };
            let original = match source
                .renames
                .as_ref()
                .map(|renames| renames.named(&column))
            {
                Some(Named::From(original)) => original,
                _ => &column,
            };
            let columns = match self.virtual_columns(table) {
                Some(_) => &[][..],
                None => self.schema.table(table).unwrap_or_default(),
            };
            if !grouped.covers(&reference, original)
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
        let skip = matches!(expr, Expr::Function(func) if func.over.is_some() || is_aggregate_call(expr))
            || (!self.grouped.expressions.is_empty()
                && self.grouped.expressions.contains(&expr.to_string()));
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

    fn post_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if self.skipping.last() == Some(&(expr as *const Expr)) {
            self.skipping.pop();
        }
        ControlFlow::Continue(())
    }
}

pub(super) fn is_aggregate_call(expr: &Expr) -> bool {
    let Expr::Function(func) = expr else {
        return false;
    };
    let name = function_name(func);
    let scalar_min_max =
        matches!(name.as_str(), "MIN" | "MAX") && positional_args(&func.args).len() >= 2;
    func.over.is_none()
        && !scalar_min_max
        && (matches!(name.as_str(), "COUNT" | "REGR_COUNT")
            || lookup(&name).is_some_and(super::registry::FunctionInfo::is_aggregate))
}

pub(super) fn has_aggregate(expr: &Expr) -> bool {
    struct Find {
        queries: usize,
    }
    impl Visitor for Find {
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
            if self.queries == 0 && is_aggregate_call(expr) {
                ControlFlow::Break(())
            } else {
                ControlFlow::Continue(())
            }
        }
    }
    expr.visit(&mut Find { queries: 0 }).is_break()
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
