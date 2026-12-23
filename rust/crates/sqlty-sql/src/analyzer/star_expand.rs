use std::collections::HashSet;
use std::sync::LazyLock;

use regex::Regex;
use sqlparser::ast::{
    Expr, ObjectName, Query, Select, SelectItem, SelectItemQualifiedWildcardKind, SetExpr,
    Statement, TableFactor, WildcardAdditionalOptions,
};
use sqlparser::keywords::ALL_KEYWORDS;
use sqlparser::tokenizer::Location;

use super::ast::leftmost_select;
use super::context::Analyzer;
use super::dialect::SqlDialect;
use super::names::object_name;
use super::preprocess::parse_first;
use super::sources::{relation_name, relations, table_source, Scope};
use super::tokens::is_word;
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
    let stars = Stars::of(&analyzer, &stmt)?;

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
        let columns = stars.columns(star.get(1).map(|m| m.as_str()))?;
        items.extend(
            columns
                .iter()
                .map(|(qualifier, col)| cast_column(qualifier, col, dialect)),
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

pub(super) fn star_columns<'s>(
    stmt: &'s Statement,
    analyzer: &Analyzer<'s>,
) -> Option<Vec<(Location, String)>> {
    let stars = Stars::of(analyzer, stmt)?;
    let mut found = Vec::new();
    for item in &stars.select.projection {
        let (reference, options) = match item {
            SelectItem::Wildcard(options) => (None, options),
            SelectItem::QualifiedWildcard(
                SelectItemQualifiedWildcardKind::ObjectName(name),
                options,
            ) => (Some(unquoted_name(name)?), options),
            SelectItem::QualifiedWildcard(..) => return None,
            _ => continue,
        };
        if *options != WildcardAdditionalOptions::default() {
            return None;
        }
        let columns = stars.columns(reference)?;
        let mut names: Vec<String> = (columns.iter())
            .map(|(qualifier, col)| qualified(qualifier, col))
            .collect();
        if let (Some(_), Some(first), Some((_, col))) =
            (reference, names.first_mut(), columns.first())
        {
            first.clone_from(&col.ident);
        }
        let names = names.join(", ");
        if !read_as_columns(&columns, analyzer.dialect) {
            return None;
        }
        found.push((options.wildcard_token.0.span.start, names));
    }
    Some(found)
}

fn read_as_columns(columns: &[(String, SchemaColumn)], dialect: SqlDialect) -> bool {
    let keyword = |name: &str| {
        let upper = name.to_ascii_uppercase();
        ALL_KEYWORDS.binary_search(&upper.as_str()).is_ok()
    };
    let mut names: Vec<&str> = columns.iter().map(|(_, col)| col.ident.as_str()).collect();
    let last = names.pop();
    names.retain(|name| keyword(name));
    if names.is_empty() && !last.is_some_and(keyword) {
        return true;
    }
    names.extend(last);
    let sql = format!("SELECT {} FROM t", names.join(", "));
    let Some(Statement::Query(query)) = parse_first(&sql, dialect) else {
        return false;
    };
    leftmost_select(&query.body).is_some_and(|select| {
        let named = (select.projection.iter())
            .filter(|item| matches!(item, SelectItem::UnnamedExpr(Expr::Identifier(_))));
        named.count() == names.len()
    })
}

fn leading_queries(query: &Query) -> impl Iterator<Item = &Query> {
    std::iter::successors(Some(query), |query| {
        let mut body = &query.body;
        while let SetExpr::SetOperation { left, .. } = body.as_ref() {
            body = left;
        }
        match body.as_ref() {
            SetExpr::Query(query) => Some(query),
            _ => None,
        }
    })
}

fn unquoted_name(name: &ObjectName) -> Option<&str> {
    let [part] = name.0.as_slice() else {
        return None;
    };
    let ident = part.as_ident()?;
    (ident.quote_style.is_none()).then_some(ident.value.as_str())
}

struct Stars<'a, 's> {
    analyzer: &'a Analyzer<'s>,
    select: &'s Select,
    sources: Vec<&'s TableFactor>,
    ctes: Vec<&'s str>,
    scope: Scope,
}

impl<'a, 's> Stars<'a, 's> {
    fn of(analyzer: &'a Analyzer<'s>, stmt: &'s Statement) -> Option<Self> {
        let Statement::Query(query) = stmt else {
            return None;
        };
        let select = leftmost_select(&query.body)?;
        let sources: Vec<&TableFactor> = relations(&select.from).collect();
        let mut names = HashSet::new();
        let mut named = sources.iter().filter_map(|factor| relation_name(factor));
        if !named.all(|name| names.insert(name.to_lowercase())) {
            return None;
        }
        let ctes = leading_queries(query)
            .filter_map(|query| query.with.as_ref())
            .flat_map(|with| &with.cte_tables)
            .map(|cte| cte.alias.name.value.as_str())
            .collect();
        let scope = sources
            .iter()
            .map(|factor| {
                let mut source = table_source(factor, analyzer.dialect);
                if let TableFactor::Table {
                    alias: Some(alias), ..
                } = factor
                {
                    analyzer.rename_schema_table(alias, &mut source);
                }
                source
            })
            .collect();
        Some(Self {
            analyzer,
            select,
            sources,
            ctes,
            scope,
        })
    }

    fn columns(&self, reference: Option<&str>) -> Option<Vec<(String, SchemaColumn)>> {
        if self.shadowed(reference) || !self.analyzer.star_resolvable(&self.select.from, reference)
        {
            return None;
        }
        if reference.is_none() && self.sources.len() > 1 {
            return self.every_column();
        }
        let columns = self.analyzer.schema_star_columns(reference, &self.scope)?;
        let qualifier = reference.unwrap_or_default();
        Some(
            columns
                .into_iter()
                .map(|col| (qualifier.to_string(), col))
                .collect(),
        )
    }

    fn every_column(&self) -> Option<Vec<(String, SchemaColumn)>> {
        let qualifiers = (self.sources.iter().copied())
            .map(unquoted_reference)
            .collect::<Option<Vec<_>>>()?;
        let mut found = Vec::new();
        for qualifier in qualifiers {
            let columns = (self.analyzer).schema_star_columns(Some(&qualifier), &self.scope)?;
            found.extend(columns.into_iter().map(|col| (qualifier.clone(), col)));
        }
        Some(found)
    }

    fn shadowed(&self, reference: Option<&str>) -> bool {
        self.sources.iter().any(|factor| {
            let TableFactor::Table { name, .. } = factor else {
                return false;
            };
            reference.is_none_or(|reference| {
                relation_name(factor).is_some_and(|read| read.eq_ignore_ascii_case(reference))
            }) && (self.ctes.iter()).any(|cte| cte.eq_ignore_ascii_case(&object_name(name)))
        })
    }
}

fn qualified(qualifier: &str, col: &SchemaColumn) -> String {
    match qualifier {
        "" => col.ident.clone(),
        _ => format!("{qualifier}.{}", col.ident),
    }
}

fn cast_column(qualifier: &str, col: &SchemaColumn, dialect: SqlDialect) -> String {
    let name = qualified(qualifier, col);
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
