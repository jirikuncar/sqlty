use std::sync::LazyLock;

use regex::Regex;
use sqlparser::ast::{Query, SelectItem, SetExpr, Statement, TableFactor};

use super::ast::leftmost_select;
use super::dialect::SqlDialect;
use super::names::object_name;
use super::preprocess::parse_first;
use super::query::Analyzer;
use super::scope::{relation_name, relations, table_source, Scope};
use super::{SchemaColumn, SchemaData};

pub(super) static STAR_ITEM: LazyLock<Regex> =
    LazyLock::new(|| crate::regex(r"^(?:(\w+)\s*\.\s*)?\*$"));

/// The query with the `*` of its SELECT list written out as `col::TYPE` items, so the row
/// type no longer changes with the schema; other items stay verbatim. `None` without a schema
/// or when a star cannot be expanded.
pub fn expand_star(sql: &str, dialect: &str, schema: Option<&SchemaData>) -> Option<String> {
    let (dialect, schema) = super::route(sql, dialect, schema);
    let schema = schema.filter(|schema| !schema.is_empty())?;
    let dialect = SqlDialect::from_name(dialect);
    let stmt = parse_first(sql, dialect)?;
    let analyzer = Analyzer::new(schema, dialect);
    let Statement::Query(query) = &stmt else {
        return None;
    };
    let select = leftmost_select(&query.body)?;
    let sources: Vec<&TableFactor> = relations(&select.from).collect();
    let ctes: Vec<&str> = query
        .with
        .iter()
        .flat_map(|with| &with.cte_tables)
        .map(|cte| cte.alias.name.value.as_str())
        .collect();
    let scope: Scope = sources
        .iter()
        .map(|factor| {
            let mut source = table_source(factor, dialect);
            if let TableFactor::Table {
                alias: Some(alias), ..
            } = factor
            {
                analyzer.rename_schema_table(alias, &mut source);
            }
            source
        })
        .collect();

    let upper = sql.to_ascii_uppercase();
    let select_idx = top_level(&upper, "SELECT", 0)?;
    let from_idx = top_level(&upper, "FROM", select_idx)?;

    let mut items = Vec::new();
    let mut has_star = false;
    for item in split_top_level(&sql[select_idx + "SELECT".len()..from_idx]) {
        let Some(star) = STAR_ITEM.captures(item) else {
            items.push(item.to_string());
            continue;
        };
        let reference = star.get(1).map(|m| m.as_str());
        if reference.is_none() && sources.len() > 1 {
            if !analyzer.star_resolvable(&select.from, None) {
                return None;
            }
            for factor in &sources {
                let qualifier = unquoted_reference(factor)?;
                if ctes.iter().any(|cte| cte.eq_ignore_ascii_case(&qualifier)) {
                    return None;
                }
                let columns = analyzer.schema_star_columns(Some(&qualifier), &scope)?;
                items.extend(
                    columns
                        .iter()
                        .map(|col| cast_column(&qualifier, col, dialect)),
                );
            }
            has_star = true;
            continue;
        }
        let shadowed_by_cte = sources.iter().any(|factor| {
            let TableFactor::Table { name, .. } = factor else {
                return false;
            };
            reference.is_none_or(|reference| {
                relation_name(factor).is_some_and(|read| read.eq_ignore_ascii_case(reference))
            }) && ctes
                .iter()
                .any(|cte| cte.eq_ignore_ascii_case(&object_name(name)))
        });
        if shadowed_by_cte || !analyzer.star_resolvable(&select.from, reference) {
            return None;
        }
        let columns = analyzer.schema_star_columns(reference, &scope)?;
        let qualifier = reference.unwrap_or_default();
        items.extend(
            columns
                .iter()
                .map(|col| cast_column(qualifier, col, dialect)),
        );
        has_star = true;
    }
    has_star.then(|| {
        format!(
            "{}SELECT {} {}",
            &sql[..select_idx],
            items.join(", "),
            &sql[from_idx..]
        )
    })
}

fn cast_column(qualifier: &str, col: &SchemaColumn, dialect: SqlDialect) -> String {
    let name = if qualifier.is_empty() {
        col.ident.clone()
    } else {
        format!("{qualifier}.{}", col.ident)
    };
    if dialect.has_cast_operator() && !col.sql_type.is_empty() {
        format!("{name}::{}", col.sql_type)
    } else {
        name
    }
}

fn unquoted_reference(factor: &TableFactor) -> Option<String> {
    let ident = match factor {
        TableFactor::Table {
            alias: Some(alias), ..
        } => &alias.name,
        TableFactor::Table { name, .. } => name.0.last()?.as_ident()?,
        _ => return None,
    };
    ident.quote_style.is_none().then(|| ident.value.clone())
}

fn wildcards(items: &[SelectItem], clause: &str) -> Option<String> {
    let found: Vec<String> = items
        .iter()
        .filter(|item| {
            matches!(
                item,
                SelectItem::Wildcard(_) | SelectItem::QualifiedWildcard(..)
            )
        })
        .map(ToString::to_string)
        .collect();
    (!found.is_empty()).then(|| format!("{clause} {}", found.join(", ")))
}

pub(super) fn statement_stars(stmt: &Statement, stars: &mut Vec<String>) {
    let returning = match stmt {
        Statement::Query(query) => return query_stars(query, stars),
        Statement::Insert(insert) => &insert.returning,
        Statement::Update(update) => &update.returning,
        Statement::Delete(delete) => &delete.returning,
        _ => return,
    };
    stars.extend(
        returning
            .as_deref()
            .and_then(|items| wildcards(items, "RETURNING")),
    );
}

fn query_stars(query: &Query, stars: &mut Vec<String>) {
    for cte in query.with.iter().flat_map(|with| &with.cte_tables) {
        let mut inner = Vec::new();
        query_stars(&cte.query, &mut inner);
        stars.extend(
            inner
                .into_iter()
                .map(|star| format!("WITH {} AS ({star})", cte.alias.name)),
        );
    }
    body_stars(&query.body, stars);
}

fn body_stars(body: &SetExpr, stars: &mut Vec<String>) {
    match body {
        SetExpr::Select(select) => stars.extend(wildcards(&select.projection, "SELECT")),
        SetExpr::Query(query) => query_stars(query, stars),
        SetExpr::SetOperation { left, right, .. } => {
            body_stars(left, stars);
            body_stars(right, stars);
        }
        SetExpr::Insert(stmt) | SetExpr::Update(stmt) | SetExpr::Delete(stmt) => {
            statement_stars(stmt, stars);
        }
        _ => {}
    }
}

pub(super) fn is_word(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || !byte.is_ascii()
}

pub(super) fn top_level(sql_upper: &str, keyword: &str, start: usize) -> Option<usize> {
    let bytes = sql_upper.as_bytes();
    let mut depth = 0i32;
    for i in 0..bytes.len() {
        match bytes[i] {
            b'(' => depth += 1,
            b')' => depth -= 1,
            _ => {}
        }
        let end = i + keyword.len();
        if i >= start
            && depth == 0
            && sql_upper.as_bytes().get(i..end) == Some(keyword.as_bytes())
            && (i == 0 || !is_word(bytes[i - 1]))
            && (end == bytes.len() || !is_word(bytes[end]))
        {
            return Some(i);
        }
    }
    None
}

pub(super) fn split_top_level(text: &str) -> Vec<&str> {
    let mut items = Vec::new();
    let (mut depth, mut start) = (0i32, 0);
    for (i, byte) in text.bytes().enumerate() {
        match byte {
            b'(' => depth += 1,
            b')' => depth -= 1,
            b',' if depth == 0 => {
                items.push(text[start..i].trim());
                start = i + 1;
            }
            _ => {}
        }
    }
    items.push(text[start..].trim());
    items
}

#[cfg(test)]
mod tests {
    use sqlparser::dialect::PostgreSqlDialect;
    use sqlparser::parser::Parser;

    use super::*;

    #[test]
    fn only_a_table_has_an_unquoted_reference() {
        let reference = |sql: &str| {
            let factor = Parser::new(&PostgreSqlDialect {})
                .try_with_sql(sql)
                .and_then(|mut parser| parser.parse_table_factor())
                .unwrap();
            unquoted_reference(&factor)
        };
        assert_eq!(reference("public.t").as_deref(), Some("t"));
        assert_eq!(reference("(SELECT 1) s"), None);
    }
}
