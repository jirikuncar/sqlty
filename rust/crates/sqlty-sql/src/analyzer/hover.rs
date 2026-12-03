//! What a word of a query is, for hover: the result column a select item gives, or the
//! column, table, view or CTE a name stands for.
//!
//! A word at the top level of a select item (`total` in `SUM(x) AS total`, `SUM`) shows the
//! result column: its Python and SQL types and the inference rules behind them, as
//! `sqlty check --explain` reads them. A function name before `(` shows the overloads that
//! take as many arguments as the call passes, with their documentation (below the result
//! column of a whole select item). Any other name is looked up as completion would
//! offer it at the end of the word, so it costs what completion does; a word before `.`
//! lists the columns of that relation.
//!
//! ```
//! use sqlty_sql::analyzer::{hover, load_schema_with_skipped};
//!
//! let (schema, _) =
//!     load_schema_with_skipped("CREATE TABLE users (id INTEGER NOT NULL, name TEXT)", "postgres");
//! let sql = "SELECT name FROM users WHERE id = 1";
//! let found = hover(sql, sql.find("id").unwrap(), "postgres", Some(&schema)).unwrap();
//! assert_eq!(found.contents, "Column `id` of `users`: `INT NOT NULL`");
//! assert_eq!(&sql[found.range], "id");
//! ```

use std::fmt::Write as _;
use std::ops::Range;

use super::complete::complete;
use super::cursor_lex::{lex, Tok};
use super::result_keys::{result_keys, select_list, SelectList};
use super::signature_help::unquoted;
use super::{analyze_select, explain_select, SchemaData, SqlDialect};
use crate::catalog::Columns;
use crate::column::Column;
use crate::editor::{Candidate, CandidateKind};
use crate::signatures::signatures;

/// What a word of a query is.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Hover {
    /// The bytes of the word.
    pub range: Range<usize>,
    /// What it is, in Markdown.
    pub contents: String,
}

const SHOWN: usize = 50;

/// What the word at byte `cursor` of `query` is; `None` outside a word, or for a word that
/// names nothing the schema or the query defines.
pub fn hover(
    query: &str,
    cursor: usize,
    dialect: &str,
    schema: Option<&SchemaData>,
) -> Option<Hover> {
    let (dialect, schema) = super::route(query, dialect, schema);
    let schema = schema.unwrap_or_else(|| crate::analyzer::empty(SqlDialect::from_name(dialect)));
    let tokens = lex(query)?;
    let at = tokens
        .iter()
        .position(|tok| tok.word && tok.span.start <= cursor && cursor <= tok.span.end)?;
    let word = &tokens[at];
    let called = tokens.get(at + 1).is_some_and(|tok| tok.text == "(");
    let function = || {
        called
            .then(|| function(word, Some(arguments(&tokens, at + 1)), dialect, schema))
            .flatten()
    };
    let contents = if tokens.get(at + 1).is_some_and(|tok| tok.text == ".") {
        qualifier(query, word, &tokens[at + 1], dialect, schema)
    } else if let Some(text) = result_key(query, &tokens, at, dialect, schema) {
        Some(text)
    } else {
        match select_item(&tokens, at) {
            Some(item) if word.depth == item.depth => {
                let column = match result_column(query, &item, dialect, schema) {
                    Some(text) if reads_only(&tokens, at) => {
                        Some(match candidate(query, word, dialect, schema) {
                            Some(Candidate {
                                kind: CandidateKind::Column,
                                description: Some(description),
                                ..
                            }) => format!("{text}\n\n{description}"),
                            _ => text,
                        })
                    }
                    column => column,
                };
                match (column, function()) {
                    (Some(column), Some(function)) => {
                        Some(format!("{column}\n\n---\n\n{function}"))
                    }
                    (column, function) => column
                        .or(function)
                        .or_else(|| named(query, word, dialect, schema)),
                }
            }
            Some(item) => function()
                .or_else(|| named(query, word, dialect, schema))
                .or_else(|| result_column(query, &item, dialect, schema)),
            None => function().or_else(|| named(query, word, dialect, schema)),
        }
    }?;
    Some(Hover {
        range: word.span.clone(),
        contents,
    })
}

fn reads_only(tokens: &[Tok], at: usize) -> bool {
    let is = |at: usize, words: &[&str]| {
        tokens
            .get(at)
            .is_some_and(|tok| words.iter().any(|w| tok.text.eq_ignore_ascii_case(w)))
    };
    let start = match at.checked_sub(2) {
        Some(qualifier) if is(at - 1, &["."]) => qualifier,
        _ => at,
    };
    let starts = start == 0 || is(start - 1, &[",", "SELECT", "DISTINCT", "ALL"]);
    let ends =
        at + 1 == tokens.len() || is(at + 1, &[",", "AS", ")", ";"]) || is(at + 1, &AFTER_SELECT);
    starts && ends
}

fn candidate(query: &str, word: &Tok, dialect: &str, schema: &SchemaData) -> Option<Candidate> {
    let found = complete(query, word.span.end, dialect, Some(schema), SHOWN);
    let typed = schema.fold_typed(&word.text);
    found
        .candidates
        .into_iter()
        .find(|c| c.kind != CandidateKind::Result && schema.fold_typed(&c.label) == typed)
}

fn named(query: &str, word: &Tok, dialect: &str, schema: &SchemaData) -> Option<String> {
    let candidate = &candidate(query, word, dialect, schema)?;
    let mut text = match candidate.kind {
        CandidateKind::Column => {
            let source = candidate.detail.as_deref().unwrap_or("?");
            match &candidate.sql_type {
                Some(_) => format!(
                    "Column `{}` of `{source}`: `{}`",
                    candidate.label,
                    typed_as(candidate)
                ),
                None => format!("Column `{}` of `{source}`", candidate.label),
            }
        }
        CandidateKind::Cte => format!("CTE `{}` of the query", candidate.label),
        CandidateKind::Function => function(word, None, dialect, schema)?,
        CandidateKind::Keyword | CandidateKind::Result | CandidateKind::Value => return None,
        CandidateKind::Table | CandidateKind::View | CandidateKind::Join => {
            let name = match &candidate.detail {
                Some(schema) => format!("{schema}.{}", candidate.label),
                None => candidate.label.clone(),
            };
            let kind = if candidate.kind == CandidateKind::View {
                "View"
            } else {
                "Table"
            };
            let columns: Vec<Candidate> =
                match schema.columns_of(&name).unwrap_or(Columns::Table(&[])) {
                    Columns::Table(columns) => columns
                        .iter()
                        .map(|c| {
                            Candidate::column(
                                &c.ident,
                                &name,
                                Some(&c.sql_type),
                                super::Nullability::declared(c.not_null),
                            )
                        })
                        .collect(),
                    Columns::View(columns) => columns
                        .iter()
                        .map(|c| {
                            Candidate::column(&c.name, &name, c.sql_type.as_deref(), c.nullability)
                        })
                        .collect(),
                };
            let title = match &candidate.description {
                Some(text) => format!("{kind} `{name}`\n\n{text}\n"),
                None => format!("{kind} `{name}`"),
            };
            return Some(listed(title, &columns, columns.len() > SHOWN));
        }
    };
    if let Some(description) = &candidate.description {
        text.push_str("\n\n");
        text.push_str(description);
    }
    Some(text)
}

fn function(
    word: &Tok,
    arguments: Option<usize>,
    dialect: &str,
    schema: &SchemaData,
) -> Option<String> {
    let folded = schema.fold_typed(&word.text);
    let defined = schema.defines_function(&folded);
    let overloads = unquoted(&word.text).map_or(&[][..], |name| {
        signatures(SqlDialect::from_name(dialect), name)
    });
    if overloads.is_empty() && !defined {
        return None;
    }
    let mut text = String::new();
    if defined {
        let _ = write!(text, "Function `{folded}` the schema defines");
    }
    let fitting: Vec<_> = overloads
        .iter()
        .filter(|s| arguments.is_none_or(|count| s.accepts(count)))
        .collect();
    let shown = if fitting.is_empty() {
        overloads.iter().collect()
    } else {
        fitting
    };
    if shown.is_empty() {
        return Some(text);
    }
    if defined {
        text.push_str("\n\nBuilt-in:\n\n");
    }
    text.push_str("```sql\n");
    for overload in &shown {
        let _ = writeln!(text, "{}", overload.label);
    }
    let _ = write!(text, "```\n\n[Documentation]({})", shown[0].url());
    Some(text)
}

fn arguments(tokens: &[Tok], open: usize) -> usize {
    let inner = tokens[open].depth + 1;
    let mut brackets = 0usize;
    let mut commas = 0;
    let mut empty = true;
    for tok in &tokens[open + 1..] {
        if tok.depth < inner {
            break;
        }
        if tok.depth == inner && brackets == 0 && tok.text.eq_ignore_ascii_case("ORDER") {
            break;
        }
        empty = false;
        match tok.text.as_str() {
            "[" | "{" => brackets += 1,
            "]" | "}" => brackets = brackets.saturating_sub(1),
            "," if tok.depth == inner && brackets == 0 => commas += 1,
            _ => {}
        }
    }
    if empty {
        0
    } else {
        commas + 1
    }
}

fn qualifier(
    query: &str,
    word: &Tok,
    dot: &Tok,
    dialect: &str,
    schema: &SchemaData,
) -> Option<String> {
    let found = complete(query, dot.span.end, dialect, Some(schema), SHOWN);
    let mut source = found.candidates.first()?.detail.clone()?;
    if found.candidates[0].kind != CandidateKind::Column {
        return None;
    }
    if word.text.starts_with(['"', '`']) {
        source.clone_from(&word.text);
    }
    Some(listed(
        format!("Relation `{source}`"),
        &found.candidates,
        found.incomplete,
    ))
}

fn listed(title: String, columns: &[Candidate], more: bool) -> String {
    let mut text = title;
    for column in columns.iter().take(SHOWN) {
        let _ = match &column.sql_type {
            Some(_) => write!(text, "\n- `{}` `{}`", column.label, typed_as(column)),
            None => write!(text, "\n- `{}`", column.label),
        };
    }
    if more || columns.len() > SHOWN {
        text.push_str("\n- ...");
    }
    text
}

fn typed_as(column: &Candidate) -> String {
    let sql_type = column.sql_type.as_deref().unwrap_or("?");
    match column.nullable {
        Some(true) => format!("{sql_type} NULL"),
        Some(false) => format!("{sql_type} NOT NULL"),
        None => sql_type.to_string(),
    }
}

fn result_column(
    query: &str,
    item: &SelectItem,
    dialect: &str,
    schema: &SchemaData,
) -> Option<String> {
    let columns = analyze_select(query, dialect, Some(schema))?;
    let fits = match item.star {
        None => columns.len() == item.count,
        Some(star) => star > item.index && columns.len() >= item.count,
    };
    let column = columns.get(item.index).filter(|_| fits)?;
    Some(described(query, item.index, column, dialect, schema))
}

fn described(
    query: &str,
    index: usize,
    column: &Column,
    dialect: &str,
    schema: &SchemaData,
) -> String {
    let mut text = format!("Result column `{}`", column.name);
    let _ = match (column.display_type(), &column.sql_type) {
        (Some(python), Some(sql)) => write!(text, ": `{python}` (`{sql}`)"),
        (Some(python), None) => write!(text, ": `{python}`"),
        (None, Some(sql)) => write!(text, ": `{sql}`"),
        (None, None) => Ok(()),
    };
    let rule = explain_select(query, dialect, Some(schema))
        .and_then(|rules| rules.into_iter().nth(index))
        .and_then(|rules| rules.type_rule);
    if let Some(rule) = rule {
        let _ = write!(
            text,
            "\n\nTyped by `{}`: {}\n\n{}",
            rule.id, rule.reasoning, rule.reference
        );
    }
    text
}

pub(super) struct SelectItem {
    index: usize,
    count: usize,
    star: Option<usize>,
    depth: usize,
}

impl SelectItem {
    fn of(index: usize, list: &SelectList) -> Self {
        SelectItem {
            index,
            count: list.items.len(),
            star: list.star,
            depth: list.depth,
        }
    }
}

pub(super) const AFTER_SELECT: [&str; 14] = [
    "FROM",
    "INTO",
    "WHERE",
    "GROUP",
    "HAVING",
    "WINDOW",
    "ORDER",
    "LIMIT",
    "OFFSET",
    "FETCH",
    "FOR",
    "UNION",
    "INTERSECT",
    "EXCEPT",
];

fn select_item(tokens: &[Tok], at: usize) -> Option<SelectItem> {
    let list = select_list(tokens, first_select(tokens)?);
    let index = list.items.iter().position(|item| item.contains(&at))?;
    Some(SelectItem::of(index, &list))
}

fn result_key(
    query: &str,
    tokens: &[Tok],
    at: usize,
    dialect: &str,
    schema: &SchemaData,
) -> Option<String> {
    let word = &tokens[at];
    let ends = tokens.get(at + 1).is_none_or(|next| {
        next.depth < word.depth
            || matches!(next.text.as_str(), "," | ";")
            || (next.word && AFTER_KEY.iter().any(|w| next.text.eq_ignore_ascii_case(w)))
    });
    let keys = ends.then(|| result_keys(query, &tokens[..at], dialect, schema))??;
    let index = keys.named(&word.text)?;
    let position = word.text.starts_with(|c: char| c.is_ascii_digit());
    let shadowed =
        || candidate(query, word, dialect, schema).is_some_and(|c| c.kind == CandidateKind::Column);
    if !keys.order && !position && shadowed() {
        return None;
    }
    let column = keys.results[index].column.as_ref()?;
    Some(described(keys.analyzed, index, column, dialect, schema))
}

const AFTER_KEY: [&str; 15] = [
    "ASC",
    "DESC",
    "NULLS",
    "COLLATE",
    "LIMIT",
    "OFFSET",
    "FETCH",
    "HAVING",
    "ORDER",
    "WINDOW",
    "UNION",
    "INTERSECT",
    "EXCEPT",
    "FOR",
    "QUALIFY",
];

fn first_select(tokens: &[Tok]) -> Option<usize> {
    let is = |tok: &Tok, words: &[&str]| {
        tok.word && words.iter().any(|w| tok.text.eq_ignore_ascii_case(w))
    };
    let depth = tokens
        .iter()
        .filter(|tok| is(tok, &["SELECT"]))
        .map(|tok| tok.depth)
        .min()?;
    let first = tokens
        .iter()
        .position(|tok| tok.depth == depth && is(tok, &["SELECT"]))?;
    let dml = tokens[..first]
        .iter()
        .any(|tok| tok.depth == depth && is(tok, &["INSERT", "UPDATE", "DELETE", "MERGE"]));
    (!dml).then_some(first)
}
