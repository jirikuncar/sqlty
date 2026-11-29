//! `duplicate-column`: result columns that share a name.

use std::collections::HashMap;

use sqlparser::ast::{CastKind, Expr, SelectItem, Statement};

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
    shared
        .into_iter()
        .map(|(name, at)| {
            let items: Vec<String> = at
                .iter()
                .map(|&i| match &sources {
                    Some(sources) => format!("`{}`", sources[i].0),
                    None => (i + 1).to_string(),
                })
                .collect();
            let last = sources
                .as_ref()
                .map_or(name, |sources| sources[at[at.len() - 1]].1.as_str());
            let alias = match last.split_once('.') {
                Some((qualifier, column)) if column == name => format!("{qualifier}_{name}"),
                _ => format!("{name}_{}", at.len()),
            };
            let (listed, tail) = items.split_at(items.len() - 1);
            let quantity = if items.len() == 2 { "both" } else { "all" };
            format!(
                "columns {} and {} are {quantity} named `{name}`, and a row mapped by name keeps \
                 only the last: alias one, as in `{last} AS {alias}`",
                listed.join(", "),
                tail[0],
            )
        })
        .collect()
}

/// The text of each result column's projection item, `*` expanded and without the `::TYPE`
/// the expansion adds, and of its expression.
fn sources(sql: &str, dialect: &str, schema: Option<&SchemaData>) -> Option<Vec<(String, String)>> {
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
    Some(
        select
            .projection
            .iter()
            .map(|item| match item {
                SelectItem::UnnamedExpr(Expr::Cast {
                    kind: CastKind::DoubleColon,
                    expr,
                    ..
                }) => (expr.to_string(), expr.to_string()),
                SelectItem::ExprWithAlias { expr, .. } => (item.to_string(), expr.to_string()),
                item => (item.to_string(), item.to_string()),
            })
            .collect(),
    )
}
