use std::fmt;
use std::ops::ControlFlow;

use sqlparser::ast::{
    Expr, Function, FunctionArguments, GroupByExpr, Ident, JoinConstraint, JoinOperator,
    NamedWindowDefinition, NamedWindowExpr, Query, Select, SelectItem, Spanned, TableFactor, Visit,
    Visitor, WindowSpec, WindowType,
};

use super::context::{Analyzer, Barred};
use super::dialect::SqlDialect;
use super::sources::Scope;
use crate::diagnostics::Rule;
use crate::signatures::signatures;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Call {
    Aggregate,
    Window,
    WindowWithoutOver,
    SetReturning,
}

#[derive(Clone, Copy)]
struct Allows {
    aggregates: bool,
    windows: bool,
    sets: bool,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Clause {
    SelectList,
    Joins,
    Where,
    AggregatedWhere,
    GroupBy,
    Having,
    Arguments,
    Filter,
}

const NAMES: [(Clause, &str); 8] = [
    (Clause::SelectList, "the select list"),
    (Clause::Joins, "JOIN conditions"),
    (Clause::Where, "WHERE"),
    (Clause::AggregatedWhere, "WHERE"),
    (Clause::GroupBy, "GROUP BY"),
    (Clause::Having, "HAVING"),
    (Clause::Arguments, "aggregate arguments"),
    (Clause::Filter, "FILTER"),
];

impl fmt::Display for Clause {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let mut names = NAMES.iter().filter(|(clause, _)| clause == self);
        names.try_for_each(|(_, name)| f.write_str(name))
    }
}

const NOTHING: Allows = Allows {
    aggregates: false,
    windows: false,
    sets: false,
};

impl Analyzer<'_> {
    pub(super) fn check_misplaced_calls(&self, select: &Select, scope: &Scope) {
        let Some(database) = self.placing_database() else {
            return;
        };
        let check = |expr: &Expr, place: Clause, allows: Allows| {
            self.check_calls(expr, scope, database, place, allows);
        };
        let everything = Allows {
            aggregates: true,
            windows: true,
            sets: true,
        };
        for item in &select.projection {
            if let SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } = item {
                check(expr, Clause::SelectList, everything);
            }
        }
        if let Some(selection) = &select.selection {
            let place = if self.aggregates(select) {
                Clause::AggregatedWhere
            } else {
                Clause::Where
            };
            check(selection, place, NOTHING);
        }
        for on in select
            .from
            .iter()
            .flat_map(|table| &table.joins)
            .filter_map(|join| match &join.join_operator {
                JoinOperator::Join(JoinConstraint::On(on))
                | JoinOperator::Inner(JoinConstraint::On(on))
                | JoinOperator::Left(JoinConstraint::On(on))
                | JoinOperator::LeftOuter(JoinConstraint::On(on))
                | JoinOperator::Right(JoinConstraint::On(on))
                | JoinOperator::RightOuter(JoinConstraint::On(on))
                | JoinOperator::FullOuter(JoinConstraint::On(on)) => Some(on),
                _ => None,
            })
        {
            check(on, Clause::Joins, NOTHING);
        }
        if let GroupByExpr::Expressions(keys, _) = &select.group_by {
            for key in keys {
                check(
                    self.aliased(key, select, scope).unwrap_or(key),
                    Clause::GroupBy,
                    Allows {
                        sets: true,
                        ..NOTHING
                    },
                );
            }
        }
        if let Some(having) = &select.having {
            let aggregates = Allows {
                aggregates: true,
                ..NOTHING
            };
            check(having, Clause::Having, aggregates);
        }
    }

    pub(super) fn check_written_rows(&self, selection: &Expr, scope: &Scope) {
        if let Some(database) = self.placing_database() {
            self.check_calls(selection, scope, database, Clause::Where, NOTHING);
        }
    }

    pub(super) fn check_windows(&self, select: &Select, order_by: &[&Expr]) {
        let parents: Vec<Ident> = window_definitions(select)
            .filter_map(|(spec, parent)| spec.map_or(parent, |spec| spec.window_name.as_ref()))
            .cloned()
            .collect();
        let Some(database) = self.placing_database() else {
            return;
        };
        let mut used = Windows::default();
        let _ = select.projection.visit(&mut used);
        let _ = select.selection.visit(&mut used);
        let _ = select.having.visit(&mut used);
        let _ = order_by.iter().try_for_each(|key| key.visit(&mut used));
        if matches!(self.dialect, SqlDialect::Postgres(_)) {
            used.found.extend(parents);
        }
        for name in used.found {
            let defined = select
                .named_window
                .iter()
                .any(|NamedWindowDefinition(window, _)| {
                    window.value.eq_ignore_ascii_case(&name.value)
                });
            if !defined {
                let _at = self.diag.at(name.span);
                self.diag.record(
                    Rule::RejectedQuery,
                    format!(
                        "{database} rejects window `{}`, which no WINDOW clause defines",
                        name.value
                    ),
                );
            }
        }
    }

    fn placing_database(&self) -> Option<&'static str> {
        match self.dialect {
            SqlDialect::Postgres(_) | SqlDialect::Sqlite => Some(self.dialect.database()),
            _ => None,
        }
    }

    fn aggregates(&self, select: &Select) -> bool {
        let mut found = false;
        let _ = select.projection.visit(&mut Calls::new(|call, func| {
            found |= self.call_kind(call, func) == Some(Call::Aggregate);
            false
        }));
        found || !matches!(&select.group_by, GroupByExpr::Expressions(keys, _) if keys.is_empty())
    }

    pub(super) fn placed_call(&self, node: &impl Visit) -> Option<&'static str> {
        let mut found = None;
        let _ = node.visit(&mut Calls::new(|call, func| {
            let kind = match self.call_kind(call, func) {
                _ if !func.within_group.is_empty() => Some("with aggregate functions"),
                Some(Call::Aggregate) => Some("with aggregate functions"),
                Some(Call::Window | Call::WindowWithoutOver) => Some("with window functions"),
                _ => (self.is_set_returning(func))
                    .then_some("with set-returning functions in the select list"),
            };
            found = found.or(kind);
            false
        }));
        found
    }

    fn reads_tables_only(&self, scope: &Scope) -> bool {
        (scope.iter().filter_map(|source| source.table.named()))
            .all(|table| self.virtual_columns(table).is_none())
    }

    fn check_calls(
        &self,
        node: &impl Visit,
        scope: &Scope,
        database: &str,
        place: Clause,
        allows: Allows,
    ) {
        let _ = node.visit(&mut Calls::new(|call: &Expr, func: &Function| {
            let kind = self.call_kind(call, func);
            match kind {
                Some(Call::WindowWithoutOver) => {
                    self.record_misplaced(
                        call,
                        format!(
                            "{database} rejects window function `{}` without OVER",
                            func.name
                        ),
                    );
                }
                Some(Call::Window) if !allows.windows => {
                    self.record_misplaced(
                        call,
                        format!("{database} rejects window functions in {place}"),
                    );
                }
                Some(Call::Aggregate) => {
                    if let Some(place) = self.aggregate_barred(func, scope, place, allows) {
                        self.record_misplaced(
                            call,
                            format!("{database} rejects aggregate functions in {place}"),
                        );
                    } else {
                        self.check_calls(&func.args, scope, database, Clause::Arguments, NOTHING);
                        self.check_calls(
                            &func.within_group,
                            scope,
                            database,
                            Clause::Arguments,
                            NOTHING,
                        );
                        self.check_calls(&func.filter, scope, database, Clause::Filter, NOTHING);
                    }
                }
                Some(Call::SetReturning) if !allows.sets => {
                    self.record_misplaced(
                        call,
                        format!("{database} rejects set-returning functions in {place}"),
                    );
                }
                Some(Call::SetReturning) => return false,
                Some(Call::Window) | None => {}
            }
            kind.is_some()
        }));
    }

    fn aliased<'s>(&self, key: &Expr, select: &'s Select, scope: &Scope) -> Option<&'s Expr> {
        let Expr::Identifier(name) = key else {
            return None;
        };
        if self.resolves_in(None, name, scope) {
            return None;
        }
        select.projection.iter().find_map(|item| match item {
            SelectItem::ExprWithAlias { expr, alias }
                if alias.value.eq_ignore_ascii_case(&name.value) =>
            {
                Some(expr)
            }
            _ => None,
        })
    }

    fn record_misplaced(&self, call: &Expr, message: String) {
        let _at = self.diag.at(call.span());
        self.diag.record(Rule::RejectedQuery, message);
    }

    fn call_kind(&self, call: &Expr, func: &Function) -> Option<Call> {
        let [name] = func.name.0.as_slice() else {
            return self.returns_set(func).then_some(Call::SetReturning);
        };
        let name = name.as_ident()?;
        let count = match &func.args {
            FunctionArguments::List(list) => list.args.len(),
            _ => 0,
        };
        if func.over.is_none() && self.defines_aggregate(func) {
            return Some(Call::Aggregate);
        }
        let (mut accepted, mut window, mut aggregate) = (false, true, self.is_aggregate(call));
        for signature in signatures(self.dialect, &name.value) {
            if signature.accepts(count) {
                let page = signature.page();
                accepted = true;
                window &= page.contains("window");
                aggregate |= page.contains("agg");
            }
        }
        let (window, aggregate) = (accepted && window, accepted && aggregate);
        match (&func.over, window, aggregate) {
            (Some(_), ..) => Some(Call::Window),
            (None, true, _) if func.within_group.is_empty() => Some(Call::WindowWithoutOver),
            (None, _, true) => Some(Call::Aggregate),
            _ if self.returns_set(func) => Some(Call::SetReturning),
            _ => None,
        }
    }

    fn returns_set(&self, func: &Function) -> bool {
        matches!(self.dialect, SqlDialect::Postgres(_)) && self.is_set_returning(func)
    }

    fn aggregate_barred(
        &self,
        func: &Function,
        scope: &Scope,
        place: Clause,
        allows: Allows,
    ) -> Option<Clause> {
        let own = (!allows.aggregates).then_some(place);
        if self.outer.is_empty() {
            return own;
        }
        let mut columns = Columns::default();
        if func.visit(&mut columns).is_break() {
            return None;
        }
        let here = |(qualifier, column): &(Option<Ident>, Ident)| {
            self.resolves_in(qualifier.as_ref(), column, scope)
        };
        if columns.found.is_empty() || columns.found.iter().any(here) {
            return own;
        }
        let owners: Option<Vec<usize>> = (columns.found.iter())
            .map(|name| self.outer_position(name, scope))
            .collect();
        let owner = owners?.into_iter().min()?;
        match (self.dialect, place) {
            (SqlDialect::Sqlite, Clause::Where) => own,
            (SqlDialect::Sqlite, Clause::SelectList) => None,
            (SqlDialect::Sqlite, _) if !self.reads_tables_only(scope) => None,
            _ => Barred::clause(self.barred.as_deref(), self.outer.len() - 1 - owner),
        }
    }
}

pub(crate) fn any_call<V: Visit>(node: &V, test: impl Fn(&Expr, &Function) -> bool) -> bool {
    let mut found = false;
    let mut calls = Calls::new(|expr, func| {
        found |= test(expr, func);
        found
    });
    let _ = node.visit(&mut calls);
    found
}

struct Calls<F> {
    found: F,
    skipping: Option<*const Expr>,
    queries: usize,
}

impl<F: FnMut(&Expr, &Function) -> bool> Calls<F> {
    fn new(found: F) -> Self {
        Self {
            found,
            skipping: None,
            queries: 0,
        }
    }
}

impl<F: FnMut(&Expr, &Function) -> bool> Visitor for Calls<F> {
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
        if let (None, 0, Expr::Function(func)) = (self.skipping, self.queries, expr) {
            if (self.found)(expr, func) {
                self.skipping = Some(expr as *const Expr);
            }
        }
        ControlFlow::Continue(())
    }

    fn post_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        if self.skipping == Some(expr as *const Expr) {
            self.skipping = None;
        }
        ControlFlow::Continue(())
    }
}

pub(super) fn columns_read(call: &Expr) -> Vec<(Option<Ident>, Ident)> {
    let mut columns = Columns::default();
    match call.visit(&mut columns) {
        ControlFlow::Break(()) => Vec::new(),
        ControlFlow::Continue(()) => columns.found,
    }
}

#[derive(Default)]
struct Columns {
    found: Vec<(Option<Ident>, Ident)>,
}

impl Visitor for Columns {
    type Break = ();

    fn pre_visit_table_factor(&mut self, _factor: &TableFactor) -> ControlFlow<()> {
        ControlFlow::Break(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        match expr {
            Expr::Identifier(column) => self.found.push((None, column.clone())),
            Expr::CompoundIdentifier(parts) => self.found.extend(
                parts
                    .windows(2)
                    .last()
                    .map(|pair| (Some(pair[0].clone()), pair[1].clone())),
            ),
            _ => {}
        }
        ControlFlow::Continue(())
    }
}

#[derive(Default)]
struct Windows {
    found: Vec<Ident>,
    queries: usize,
}

impl Visitor for Windows {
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
        if let (
            0,
            Expr::Function(Function {
                over: Some(over), ..
            }),
        ) = (self.queries, expr)
        {
            match over {
                WindowType::NamedWindow(name) => self.found.push(name.clone()),
                WindowType::WindowSpec(spec) => self.found.extend(spec.window_name.clone()),
            }
        }
        ControlFlow::Continue(())
    }
}

pub(super) fn window_definitions(
    select: &Select,
) -> impl Iterator<Item = (Option<&WindowSpec>, Option<&Ident>)> {
    select
        .named_window
        .iter()
        .map(|NamedWindowDefinition(_, window)| match window {
            NamedWindowExpr::WindowSpec(spec) => (Some(spec), None),
            NamedWindowExpr::NamedWindow(parent) => (None, Some(parent)),
        })
}
