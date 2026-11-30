//! `duplicate-column`: result columns that share a name.

use std::collections::{HashMap, HashSet};

use sqlparser::ast::{CastKind, Expr, Ident, SelectItem, Statement};

use super::dialect::SqlDialect;
use super::preprocess::parse_first;
use super::query::leftmost_select;
use super::{expand_star, SchemaData};

/// A message for each name that several of the result columns `names` share, naming the
/// projection items that make them; empty when the names are unique.
pub fn duplicate_columns(
    names: &[&str],
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
) -> Vec<String> {
    let mut positions: HashMap<&str, Vec<usize>> = HashMap::new();
    for (index, name) in names.iter().enumerate() {
        positions.entry(name).or_default().push(index);
    }
    let mut shared: Vec<(&str, Vec<usize>)> = positions
        .into_iter()
        .filter(|(_, at)| at.len() > 1)
        .collect();
    if shared.is_empty() {
        return Vec::new();
    }
    shared.sort_by_key(|(_, at)| at[0]);
    let sources = sources(sql, dialect, schema).filter(|sources| sources.len() == names.len());
    let taken: HashSet<&str> = names.iter().copied().collect();
    shared
        .into_iter()
        .map(|(name, at)| {
            let items: Vec<String> = at
                .iter()
                .map(|&i| match &sources {
                    Some(sources) => format!("`{}`", sources[i].text),
                    None => (i + 1).to_string(),
                })
                .collect();
            let last = sources.as_ref().map(|sources| &sources[at[at.len() - 1]]);
            let alias = alias(name, last, at.len(), &taken);
            let expr = last.map_or(name, |last| last.expr.as_str());
            let (listed, tail) = items.split_at(items.len() - 1);
            let quantity = if items.len() == 2 { "both" } else { "all" };
            format!(
                "columns {} and {} are {quantity} named `{name}`, and a row mapped by name keeps \
                 only the last: alias one, as in `{expr} AS {alias}`",
                listed.join(", "),
                tail[0],
            )
        })
        .collect()
}

/// A projection item: its text, and that of its expression.
struct Source {
    text: String,
    expr: String,
    /// `t` and `id` of a `t.id`.
    qualified: Option<(Ident, Ident)>,
}

/// A name for `last`, the `count`-th column named `name`, that no column has: `t_id` for a
/// `t.id`, else `id_2`, ..., quoted as `last` is.
fn alias(name: &str, last: Option<&Source>, count: usize, taken: &HashSet<&str>) -> Ident {
    let (base, quote) = match last.and_then(|last| last.qualified.as_ref()) {
        Some((table, column)) => (
            format!("{}_{name}", table.value),
            table.quote_style.or(column.quote_style),
        ),
        None => (format!("{name}_{count}"), None),
    };
    let unique = (1..)
        .map(|n| {
            if n == 1 {
                base.clone()
            } else {
                format!("{base}_{n}")
            }
        })
        .find(|candidate| !taken.contains(candidate.as_str()))
        .unwrap_or(base);
    Ident {
        quote_style: quote,
        ..Ident::new(unique)
    }
}

/// Each result column's projection item, `*` expanded and without the `::TYPE` the expansion
/// adds.
fn sources(sql: &str, dialect: &str, schema: Option<&SchemaData>) -> Option<Vec<Source>> {
    let expanded = expand_star(sql, dialect, schema);
    let (routed, _) = super::route(sql, dialect, schema);
    let Statement::Query(query) = parse_first(
        expanded.as_deref().unwrap_or(sql),
        SqlDialect::from_name(routed),
    )?
    else {
        return None;
    };
    let select = leftmost_select(&query.body)?;
    select
        .projection
        .iter()
        .map(|item| {
            let (text, expr) = match item {
                SelectItem::UnnamedExpr(Expr::Cast {
                    kind: CastKind::DoubleColon,
                    expr,
                    ..
                }) => (expr.to_string(), expr.as_ref()),
                SelectItem::UnnamedExpr(expr) | SelectItem::ExprWithAlias { expr, .. } => {
                    (item.to_string(), expr)
                }
                _ => return None,
            };
            let qualified = match expr {
                Expr::CompoundIdentifier(parts) if parts.len() > 1 => Some((
                    parts[parts.len() - 2].clone(),
                    parts[parts.len() - 1].clone(),
                )),
                _ => None,
            };
            Some(Source {
                text,
                expr: expr.to_string(),
                qualified,
            })
        })
        .collect::<Option<Vec<_>>>()
}
