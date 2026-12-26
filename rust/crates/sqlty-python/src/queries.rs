//! Named queries in `.sql` files: split by their headers and checked like the queries of
//! Python source.
//!
//! | Format | Header |
//! |--------|--------|
//! | `aiosql` | `-- name: get-user^` (`-` reads as `_`; the suffix is the result shape) |
//! | `sqlc` | `-- name: GetUser :one` |
//! | `pugsql` | `-- :name get_user :one` |
//! | `pgtyped` | `/* @name GetUser */`, with its `@param` expansions |
//! | `file` | none: the file is one query, named after it |
//!
//! `auto` picks the format of each file from its first header, and `file` when it has none.
//! A query runs from the line after its header to the next header; text before the first
//! header is no query.
//!
//! The engine reads `:name` and `$1`. sqlc's `@name`, `sqlc.arg(name)`, `sqlc.narg(name)` and
//! `sqlc.slice(name)`, and aiosql's `:obj.attr`, are rewritten to `:name` and `:obj_attr` in
//! [`NamedQuery::sql`],
//! and sqlc's `sqlc.embed(t)` to the row of `t`, padded with spaces so a diagnostic's span
//! stays where it is in the file. PgTyped's `:x!` reads as `:x`, and `:x` of
//! `@param x -> (a, b)` or `@param x -> ((a, b)...)` as `(:x_a, :x_b)`: a span in one of these
//! expansions maps to its `:x`.

use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;
use sqlty_sql::analyzer::{
    self, database_name, parse, route_named, statement_ranges, unknown_named,
};

use crate::checker::{star_finding, unparsed_message};
use crate::diagnostic::{Diagnostic, Related};
use crate::edit::Edit;
use crate::lines::Lines;
pub use crate::options::Format;
use crate::options::Options;
use crate::rules::{Rule, RuleConfig, SQL_RULES};
use crate::suppress::{apply_sql, sql_ignores};

/// A query of a `.sql` file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NamedQuery {
    /// The name its library calls it by: `get_user` for aiosql's `get-user^`.
    pub name: String,
    /// Byte range of its SQL in the file, from the line after its header.
    pub body: Range<usize>,
    /// Its SQL with the placeholders of its format rewritten to `:name`, as long as `body`
    /// but for its `expansions`.
    pub sql: String,
    /// `(name in sql, name in the file)` of each rewritten aiosql `:obj.attr` and PgTyped
    /// `@param` field.
    pub renames: Vec<(String, String)>,
    /// Each sqlc `sqlc.embed(t)`, rewritten to `t.*`: `(range of t.* in sql, range of t in
    /// the body)`.
    pub embeds: Vec<(Range<usize>, Range<usize>)>,
    /// Each sqlc `sqlc.slice(name)`: its name, its range in the body and whether it is the
    /// list of an `IN (...)`, the one place sqlc allows it.
    pub slices: Vec<Slice>,
    /// Each PgTyped `@param` expansion, in order.
    pub expansions: Vec<Expansion>,
}

/// A PgTyped `@param` expansion: its range in [`NamedQuery::sql`] and the range of its `:x`
/// in the body.
pub type Expansion = (Range<usize>, Range<usize>);

impl NamedQuery {
    /// The range of the file that `span`, a range of `sql`, was written at.
    pub fn file_span(&self, span: Range<usize>) -> Range<usize> {
        let start = self.body.start;
        start + self.body_offset(span.start, false)..start + self.body_offset(span.end, true)
    }

    fn body_offset(&self, at: usize, end: bool) -> usize {
        let mut shift = 0;
        for (sql, body) in &self.expansions {
            if at < sql.start {
                break;
            }
            if at < sql.end {
                return if end { body.end } else { body.start };
            }
            shift = sql.end - body.end;
        }
        at - shift
    }

    fn sql_offset(&self, at: usize) -> usize {
        let mut shift = 0;
        for (sql, body) in &self.expansions {
            if at < body.start {
                break;
            }
            if at < body.end {
                return sql.start;
            }
            shift = sql.end - body.end;
        }
        at + shift
    }
}

/// A sqlc `sqlc.slice(name)`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slice {
    /// The parameter it names.
    pub name: String,
    /// Its range in the body of its query.
    pub span: Range<usize>,
    /// Whether it is the list of an `IN (...)`, where it is a list parameter.
    pub in_list: bool,
}

/// The rewritten SQL of a named query, its aiosql renames, its sqlc embeds and its sqlc
/// slices.
pub type Rewritten = (
    String,
    Vec<(String, String)>,
    Vec<(Range<usize>, Range<usize>)>,
    Vec<Slice>,
);

static NAME_HEADER: LazyLock<Regex> =
    LazyLock::new(|| sqlty_sql::regex(r"(?m)^[ \t]*--[ \t]*name:[ \t]*([A-Za-z_][\w-]*)([^\n]*)$"));

static PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| {
    sqlty_sql::regex(
        r#"'(?:[^']|'')*'|"(?:[^"]|"")*"|--[^\n]*|/\*(?s:.)*?\*/|::\w+|@@\w+|\bsqlc\.(?P<call>n?arg|slice)\(\s*'?(?P<arg>[A-Za-z_]\w*)'?\s*\)|\bsqlc\.embed\(\s*(?P<embed>[A-Za-z_]\w*)\s*\)|@(?P<at>[A-Za-z_]\w*)|:(?P<obj>[A-Za-z_]\w*)\.(?P<attr>[A-Za-z_]\w*)"#,
    )
});

static PUGSQL_HEADER: LazyLock<Regex> =
    LazyLock::new(|| sqlty_sql::regex(r"(?m)^[ \t]*--[ \t]*:name[ \t]+([A-Za-z_]\w*)[^\n]*$"));

static PGTYPED_HEADER: LazyLock<Regex> = LazyLock::new(|| {
    sqlty_sql::regex(r"/\*(?:[^*]|\*+[^*/])*?@name[ \t]+([A-Za-z_]\w*)(?:[^*]|\*+[^*/])*\*+/")
});

static PGTYPED_PARAM: LazyLock<Regex> = LazyLock::new(|| {
    sqlty_sql::regex(r"@param[ \t]+([A-Za-z_]\w*)[ \t]*->[ \t]*\((\(?)([^()]*)\)")
});

static PGTYPED_PLACEHOLDER: LazyLock<Regex> = LazyLock::new(|| {
    sqlty_sql::regex(
        r#"'(?:[^']|'')*'|"(?:[^"]|"")*"|--[^\n]*|/\*(?s:.)*?\*/|::\w+|:(?P<name>[A-Za-z_]\w*)"#,
    )
});

/// The named queries of `source`, a `.sql` file called `stem` (without its extension).
///
/// ```
/// use sqlty_python::queries::{split, Format};
///
/// let source = "-- name: get-user^\nSELECT 1;\n-- name: list-users\nSELECT 2;\n";
/// let names: Vec<_> = split(source, Format::Auto, "users").into_iter().map(|q| q.name).collect();
/// assert_eq!(names, ["get_user", "list_users"]);
/// ```
pub fn split(source: &str, format: Format, stem: &str) -> Vec<NamedQuery> {
    let format = match format {
        Format::Auto => detect(source),
        format => format,
    };
    let headers: Vec<(Range<usize>, String)> = match format {
        Format::Aiosql | Format::Sqlc => NAME_HEADER
            .captures_iter(source)
            .filter(|found| is_sqlc(&found[2]) == (format == Format::Sqlc))
            .map(|found| {
                let name = &found[1];
                let name = if format == Format::Aiosql {
                    name.replace('-', "_")
                } else {
                    name.to_string()
                };
                (found.get(0).map_or(0..0, |m| m.range()), name)
            })
            .collect(),
        Format::Pugsql => PUGSQL_HEADER
            .captures_iter(source)
            .map(|found| {
                (
                    found.get(0).map_or(0..0, |m| m.range()),
                    found[1].to_string(),
                )
            })
            .collect(),
        Format::Pgtyped => PGTYPED_HEADER
            .captures_iter(source)
            .map(|found| {
                let header = found.get(0).map_or(0..0, |m| m.range());
                let end = if source[header.end..].starts_with('\n') {
                    header.end
                } else {
                    header.end - 1
                };
                (header.start..end, found[1].to_string())
            })
            .collect(),
        Format::File | Format::Auto => {
            return vec![NamedQuery {
                name: stem.to_string(),
                body: 0..source.len(),
                sql: source.to_string(),
                renames: Vec::new(),
                embeds: Vec::new(),
                slices: Vec::new(),
                expansions: Vec::new(),
            }]
        }
    };
    headers
        .iter()
        .enumerate()
        .map(|(i, (header, name))| {
            let end = headers.get(i + 1).map_or(source.len(), |next| next.0.start);
            let body = (header.end + 1).min(end)..end;
            if format == Format::Pgtyped {
                let (sql, renames, expansions) =
                    pgtyped(&source[body.clone()], &source[header.clone()]);
                return NamedQuery {
                    name: name.clone(),
                    body,
                    sql,
                    renames,
                    embeds: Vec::new(),
                    slices: Vec::new(),
                    expansions,
                };
            }
            let (sql, renames, embeds, slices) = placeholders(&source[body.clone()], format);
            NamedQuery {
                name: name.clone(),
                body,
                sql,
                renames,
                embeds,
                slices,
                expansions: Vec::new(),
            }
        })
        .collect()
}

/// Where the name at byte `offset` of `source`, a `.sql` query file, is defined: the
/// [`definition`](analyzer::definition) in the query that holds it, a
/// [`Definition::Query`](analyzer::Definition::Query) in the bytes of the file.
///
/// ```
/// use sqlty_python::queries::{definition, Format};
/// use sqlty_sql::analyzer::{load_schema_with_skipped, Definition};
///
/// let schema_sql = "CREATE TABLE users (id INT);";
/// let (schema, _) = load_schema_with_skipped(schema_sql, "postgres");
/// let source = "-- name: get-user^\nSELECT u.id FROM users u;\n";
/// let found = definition(source, Format::Auto, source.find("u.").unwrap(), "postgres", Some(&schema), Some(schema_sql));
/// assert_eq!(found, Some(Definition::Query(42..43)));
/// ```
pub fn definition(
    source: &str,
    format: Format,
    offset: usize,
    dialect: &str,
    schema: Option<&analyzer::SchemaData>,
    schema_sql: Option<&str>,
) -> Option<analyzer::Definition> {
    let query = split(source, format, "")
        .into_iter()
        .find(|query| query.body.contains(&offset) || query.body.end == offset)?;
    let at = query.sql_offset(offset - query.body.start);
    let found = analyzer::definition(&query.sql, at, dialect, schema, schema_sql)?;
    Some(match found {
        analyzer::Definition::Query(range) => analyzer::Definition::Query(query.file_span(range)),
        found => found,
    })
}

/// `sql` with sqlc's or aiosql's placeholders rewritten to `:name` and `sqlc.embed(t)` to
/// `t.*`, each padded to its length, with the aiosql renames, the embeds and the slices.
///
/// ```
/// use sqlty_python::queries::{placeholders, Format};
///
/// let (sql, ..) = placeholders("id = sqlc.arg(id) AND name = @name", Format::Sqlc);
/// assert_eq!(sql, "id = :id          AND name = :name");
/// let (sql, renames, ..) = placeholders("email = :user.email", Format::Aiosql);
/// assert_eq!((sql.as_str(), renames), ("email = :user_email", vec![("user_email".into(), "user.email".into())]));
/// ```
pub fn placeholders(sql: &str, format: Format) -> Rewritten {
    let mut out = String::with_capacity(sql.len());
    let mut renames: Vec<(String, String)> = Vec::new();
    let mut embeds = Vec::new();
    let mut slices = Vec::new();
    let mut last = 0;
    for found in PLACEHOLDER.captures_iter(sql) {
        let whole = found.get(0).map_or(0..0, |m| m.range());
        let (prefix, name) = match (
            format,
            found.name("arg").or(found.name("at")),
            found.name("obj"),
            found.name("attr"),
        ) {
            (Format::Sqlc, Some(name), _, _) => {
                if found
                    .name("call")
                    .is_some_and(|call| call.as_str() == "slice")
                {
                    slices.push(Slice {
                        name: name.as_str().to_string(),
                        span: whole.clone(),
                        in_list: in_list(&sql[..whole.start], &sql[whole.end..]),
                    });
                }
                (":", name.as_str().to_string())
            }
            (Format::Sqlc, None, None, None) => match found.name("embed") {
                Some(table) => {
                    let start = out.len() + whole.start - last;
                    embeds.push((start..start + table.len() + 2, table.range()));
                    ("", format!("{}.*", table.as_str()))
                }
                None => continue,
            },
            (Format::Aiosql, None, Some(obj), Some(attr)) => {
                let name = format!("{}_{}", obj.as_str(), attr.as_str());
                let original = format!("{}.{}", obj.as_str(), attr.as_str());
                if !renames.iter().any(|(renamed, _)| *renamed == name) {
                    renames.push((name.clone(), original));
                }
                (":", name)
            }
            _ => continue,
        };
        out.push_str(&sql[last..whole.start]);
        out.push_str(prefix);
        out.push_str(&name);
        out.extend(std::iter::repeat_n(
            ' ',
            whole.len() - name.len() - prefix.len(),
        ));
        last = whole.end;
    }
    out.push_str(&sql[last..]);
    (out, renames, embeds, slices)
}

fn pgtyped(sql: &str, header: &str) -> (String, Vec<(String, String)>, Vec<Expansion>) {
    let fields: Vec<(&str, Vec<&str>)> = PGTYPED_PARAM
        .captures_iter(header)
        .filter_map(|found| {
            let (name, list) = (found.get(1)?.as_str(), found.get(3)?.as_str());
            let fields: Vec<&str> = list
                .split(',')
                .map(|field| field.trim().trim_end_matches('!'))
                .collect();
            let named = fields.iter().all(|field| {
                field.starts_with(|c: char| c.is_alphabetic() || c == '_')
                    && field.chars().all(|c| c.is_alphanumeric() || c == '_')
            });
            named.then_some((name, fields))
        })
        .collect();
    let mut out = String::with_capacity(sql.len());
    let mut renames = Vec::new();
    let mut expansions = Vec::new();
    let mut last = 0;
    for found in PGTYPED_PLACEHOLDER.captures_iter(sql) {
        let Some(name) = found.name("name") else {
            continue;
        };
        let placeholder = found.get(0).map_or(0..0, |m| m.range());
        let bang =
            sql[placeholder.end..].starts_with('!') && !sql[placeholder.end..].starts_with("!=");
        out.push_str(&sql[last..placeholder.start]);
        last = placeholder.end;
        match fields.iter().find(|(param, _)| *param == name.as_str()) {
            Some((param, fields)) => {
                let start = out.len();
                let listed: Vec<String> = fields
                    .iter()
                    .map(|field| {
                        let renamed = format!("{param}_{field}");
                        if !renames
                            .iter()
                            .any(|(known, _): &(String, String)| *known == renamed)
                        {
                            renames.push((renamed.clone(), format!("{param}.{field}")));
                        }
                        format!(":{renamed}")
                    })
                    .collect();
                out.push('(');
                out.push_str(&listed.join(", "));
                out.push(')');
                expansions.push((start..out.len(), placeholder.clone()));
            }
            None => out.push_str(&sql[placeholder.clone()]),
        }
        if bang {
            out.push(' ');
            last += 1;
        }
    }
    out.push_str(&sql[last..]);
    (out, renames, expansions)
}

fn in_list(before: &str, after: &str) -> bool {
    let Some(before) = before.trim_end().strip_suffix('(') else {
        return false;
    };
    let before = before.trim_end();
    let keyword = before.len().checked_sub(2).and_then(|at| before.get(at..));
    keyword.is_some_and(|word| word.eq_ignore_ascii_case("in"))
        && !before[..before.len() - 2].ends_with(|c: char| c.is_alphanumeric() || c == '_')
        && after.trim_start().starts_with(')')
}

fn detect(source: &str) -> Format {
    let name = NAME_HEADER.captures(source).map(|found| {
        let format = if is_sqlc(&found[2]) {
            Format::Sqlc
        } else {
            Format::Aiosql
        };
        (found.get(0).map_or(0, |m| m.start()), format)
    });
    let pugsql = PUGSQL_HEADER
        .find(source)
        .map(|found| (found.start(), Format::Pugsql));
    let pgtyped = PGTYPED_HEADER
        .find(source)
        .map(|found| (found.start(), Format::Pgtyped));
    [name, pugsql, pgtyped]
        .into_iter()
        .flatten()
        .min_by_key(|(start, _)| *start)
        .map_or(Format::File, |(_, format)| format)
}

fn spaced(source: &str, star: &Range<usize>, columns: &str) -> String {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let space = |glued: bool| if glued { " " } else { "" };
    let before = source
        .get(..star.start)
        .is_some_and(|text| text.ends_with(word));
    let after = source
        .get(star.end..)
        .is_some_and(|text| text.starts_with(word));
    format!("{}{columns}{}", space(before), space(after))
}

fn is_sqlc(rest: &str) -> bool {
    rest.trim_start().starts_with(':')
}

/// Check each statement of each named query of `source` against the database its first line
/// names (`-- sqlty: db=name`, else `unknown-database`): `unparsed-query`, `select-star` and
/// the name rules, at the name when the analyzer knows where it is written, else at the
/// statement; without what its `-- sqlty: ignore` comments drop, with their `unused-ignore`.
pub fn check_queries(
    source: &str,
    format: Format,
    stem: &str,
    options: &Options,
    rules: &RuleConfig,
) -> Vec<Diagnostic> {
    let database = database_name(source);
    let (dialect, schema) = match options.schema {
        Some(schema) => route_named(database, options.dialect.name(), schema),
        None => (options.dialect.name(), None),
    };
    let mut found = Vec::new();
    let lines = Lines::new(source);
    let mut report =
        |rule: Rule, message: String, span: Range<usize>, related: Vec<(Range<usize>, String)>| {
            if rules.is_enabled(rule) {
                found.push(Diagnostic {
                    rule,
                    message,
                    severity: rules.severity(rule),
                    line: lines.line(span.start),
                    span,
                    fix: Vec::new(),
                    related: related
                        .into_iter()
                        .map(|(span, message)| Related {
                            message,
                            line: lines.line(span.start),
                            span,
                        })
                        .collect(),
                });
            }
        };
    if let Some(message) = database.and_then(|name| unknown_named(name, options.schema)) {
        let header = source.len() - source.trim_start().len();
        let end = source[header..]
            .find('\n')
            .map_or(source.len(), |at| header + at);
        report(
            Rule::UnknownDatabase,
            message,
            header..end.min(source.len()),
            Vec::new(),
        );
    }
    let names = rules.enabled().intersects(SQL_RULES);
    let mut statements = Vec::new();
    let mut star_edits: Vec<Vec<Edit>> = Vec::new();
    for query in split(source, format, stem) {
        let body = query.sql.as_str();
        for statement in statement_ranges(body, dialect) {
            let at = query.file_span(statement.clone());
            statements.push(at.clone());
            let parsed = parse(&body[statement.clone()], dialect);
            if let Some(error) = parsed.error() {
                report(
                    Rule::UnparsedQuery,
                    unparsed_message(&error),
                    at,
                    Vec::new(),
                );
                continue;
            }
            let embeds: Vec<_> = query
                .embeds
                .iter()
                .filter(|(star, _)| statement.contains(&star.start))
                .collect();
            let stars = if embeds.is_empty() {
                parsed.result_stars()
            } else {
                let mut text = body[statement.clone()].to_string();
                for (star, _) in &embeds {
                    let at = star.start - statement.start..star.end - statement.start;
                    text.replace_range(at.clone(), &format!("{:<1$}", "1", at.len()));
                }
                parse(&text, dialect).result_stars()
            };
            if let Some((rule, message)) = star_finding(
                stars,
                &body[statement.clone()],
                schema.is_some_and(|s| !s.absent()),
            ) {
                report(rule, message, at.clone(), Vec::new());
                let columns = (schema.filter(|_| embeds.is_empty()))
                    .map(|schema| parsed.star_columns(schema))
                    .unwrap_or_default();
                let edits = (columns.into_iter())
                    .map(|(star, columns)| {
                        let star = statement.start + star;
                        let span = query.file_span(star..star + 1);
                        Edit::new(span.clone(), spaced(source, &span, &columns))
                    })
                    .filter(|edit| source.get(edit.range.clone()) == Some("*"))
                    .collect();
                star_edits.push(edits);
            }
            for slice in &query.slices {
                if !slice.in_list && statement.contains(&slice.span.start) {
                    let span =
                        query.body.start + slice.span.start..query.body.start + slice.span.end;
                    report(
                        Rule::UnsupportedSyntax,
                        format!(
                            "`{}` is only read as the list of `IN (...)`, as sqlc allows it",
                            &source[span.clone()]
                        ),
                        span,
                        Vec::new(),
                    );
                }
            }
            if !names {
                continue;
            }
            let mut diagnostics = parsed.analyze_with_diagnostics(schema).1;
            diagnostics.extend(parsed.param_conflicts(&body[statement.clone()], schema));
            diagnostics.extend(parsed.version_gaps(database, options.schema));
            for diagnostic in diagnostics {
                let mut message = diagnostic.message;
                let embed = embeds
                    .iter()
                    .find(|(star, _)| message.contains(&format!("`{}`", &body[star.clone()])));
                let span = match (embed, diagnostic.span) {
                    (Some((star, table)), _) => {
                        let written =
                            &source[query.body.start + table.start..query.body.start + table.end];
                        message = message.replace(
                            &format!("`{}`", &body[star.clone()]),
                            &format!("`sqlc.embed({written})`"),
                        );
                        query.body.start + table.start..query.body.start + table.end
                    }
                    (None, Some(span)) => {
                        query.file_span(statement.start + span.start..statement.start + span.end)
                    }
                    (None, None) => at.clone(),
                };
                let related = diagnostic
                    .related
                    .into_iter()
                    .filter_map(|related| {
                        let span = related.span?;
                        let span = statement.start + span.start..statement.start + span.end;
                        Some((query.file_span(span), related.message))
                    })
                    .collect();
                report(diagnostic.rule, message, span, related);
            }
        }
    }
    let starred = |found: &&mut Diagnostic| found.rule == Rule::SelectStar;
    for (diagnostic, edits) in found.iter_mut().filter(starred).zip(star_edits) {
        diagnostic.fix = edits;
    }
    found.sort_by_key(|diagnostic| diagnostic.span.start);
    apply_sql(&sql_ignores(source, &statements), found, rules)
}
