use std::ops::ControlFlow;

use sqlparser::ast::{
    CreateView, Distinct, Expr, GroupByExpr, ObjectName, Query, SelectItem, SetExpr, TableFactor,
    Visit, Visitor,
};

use crate::analyzer::{is_aggregate_call, SqlDialect};
use crate::catalog::fold;
use crate::column::Column;
use crate::ddl::ViewEvents;

#[derive(Clone, Debug, PartialEq)]
pub(crate) enum ViewKind {
    Materialized,
    ReadOnly,
    Updatable {
        base: String,
        expressions: Vec<String>,
    },
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct ViewWrites {
    pub(crate) kind: ViewKind,
    pub(crate) triggers: ViewEvents,
    pub(crate) rules: ViewEvents,
}

pub(super) enum Shape<'a> {
    Materialized,
    ReadOnly,
    Unknown,
    OneSource(&'a ObjectName, Vec<String>),
}

pub(super) fn shape<'a>(view: &'a CreateView, columns: &[Column]) -> Shape<'a> {
    if view.materialized {
        return Shape::Materialized;
    }
    let mut query = view.query.as_ref();
    while let SetExpr::Query(inner) = query.body.as_ref() {
        if query.with.is_some() || query.limit_clause.is_some() || query.fetch.is_some() {
            return Shape::ReadOnly;
        }
        query = inner;
    }
    let select = match query.body.as_ref() {
        SetExpr::Select(select) => select,
        SetExpr::Table(_) => return Shape::Unknown,
        _ => return Shape::ReadOnly,
    };
    let grouped = !matches!(&select.group_by, GroupByExpr::Expressions(keys, _) if keys.is_empty());
    let base = match select.from.as_slice() {
        [only] if only.joins.is_empty() => match &only.relation {
            TableFactor::Table {
                name, args: None, ..
            } => Some(name),
            _ => None,
        },
        _ => None,
    };
    let Some(base) = base.filter(|_| {
        query.with.is_none()
            && query.limit_clause.is_none()
            && query.fetch.is_none()
            && matches!(select.distinct, None | Some(Distinct::All))
            && !grouped
            && select.having.is_none()
            && !select.projection.iter().any(computes_rows)
    }) else {
        return Shape::ReadOnly;
    };
    let starred = select.projection.iter().any(|item| {
        matches!(
            item,
            SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(..)
        )
    });
    let expressions = select
        .projection
        .iter()
        .enumerate()
        .filter_map(|(at, item)| {
            let (expr, alias) = match item {
                SelectItem::UnnamedExpr(expr) => (expr, None),
                SelectItem::ExprWithAlias { expr, alias } => (expr, Some(alias)),
                _ => return None,
            };
            if is_column(expr) {
                return None;
            }
            match starred {
                false => columns.get(at).map(|column| column.name.clone()),
                true => alias
                    .filter(|_| view.columns.is_empty())
                    .map(|alias| fold(alias, SqlDialect::Postgres)),
            }
        });
    Shape::OneSource(base, expressions.collect())
}

fn is_column(expr: &Expr) -> bool {
    match expr {
        Expr::Nested(inner) => is_column(inner),
        Expr::Identifier(_) | Expr::CompoundIdentifier(_) => true,
        _ => false,
    }
}

fn computes_rows(item: &SelectItem) -> bool {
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
            let computes = matches!(expr, Expr::Function(func) if func.over.is_some())
                || is_aggregate_call(expr);
            match self.queries == 0 && computes {
                true => ControlFlow::Break(()),
                false => ControlFlow::Continue(()),
            }
        }
    }
    item.visit(&mut Find { queries: 0 }).is_break()
}
