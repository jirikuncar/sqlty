//! What can be typed at a cursor in a query, possibly unfinished, for completion.
//!
//! [`complete`] decides from the tokens before the cursor what the cursor stands for: a
//! relation (`FROM`, `JOIN`, `UPDATE`, `INTO`), a qualified column (`alias.`) or an
//! unqualified one (`SELECT`, `WHERE`, `ON`, `GROUP BY`, `ORDER BY`, `HAVING`, `SET`,
//! `RETURNING`). Relations come from the catalog's name index, O(log N + k). Columns come
//! from the relations in scope only: the cursor's word is replaced by a placeholder column
//! and the analyzer, reaching it, records the columns its scope offers (aliases, CTEs,
//! subqueries, `JOIN ... USING` included). When the query does not parse that way, a
//! token scan of its `FROM` and `JOIN` items stands in. After `JOIN`, the tables a foreign
//! key links to one already in scope come first, with their `ON` clause. An unqualified
//! column with nothing typed is offered as `alias.column` when several relations are in scope;
//! with none in scope, a typed one comes from the catalog's column index, O(log C + k).
//! Right after `FROM`, the relations that have the columns the select list names come first.
//! Columns in scope and CTEs match the typed word as a subsequence too, after the prefix
//! matches; names from an index (relations, functions) match by prefix only.
//! A typed word in an expression also completes to the functions the schema defines and the
//! dialect's built-ins (see [`crate::signatures`]), after the columns; one in `FROM` or
//! after `JOIN`, to the built-ins that return rows, after the relations.
//!
//! ```
//! use sqlty_sql::analyzer::{complete, load_schema_with_skipped, CandidateKind};
//!
//! let (schema, _) = load_schema_with_skipped(
//!     "CREATE TABLE users (id INTEGER NOT NULL, name TEXT); CREATE TABLE usage (n INTEGER)",
//!     "postgres",
//! );
//! let found = complete("SELECT * FROM us", 16, "postgres", Some(&schema), 50);
//! let labels: Vec<_> = found.candidates.iter().map(|c| c.label.as_str()).collect();
//! assert_eq!(labels, ["usage", "users"]);
//! assert_eq!(found.replace, 14..16);
//!
//! let found = complete("SELECT u. FROM users u", 9, "postgres", Some(&schema), 50);
//! let columns: Vec<_> = found.candidates.iter().map(|c| (c.label.as_str(), c.kind)).collect();
//! assert_eq!(columns, [("id", CandidateKind::Column), ("name", CandidateKind::Column)]);
//! ```

use std::collections::HashMap;
use std::ops::Range;

use super::keywords::keywords;
use super::nullability::Nullability;
use super::result_keys::result_keys;
use super::{parse, SchemaData, SqlDialect};
use crate::catalog::{ColumnOf, Columns, RelationKind, RelationRef};
use crate::signatures::Signature;

/// The column name the cursor's word is replaced by, which no schema defines.
pub(super) const PLACEHOLDER: &str = "__sqlty_cursor__";

/// What a completion inserts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateKind {
    /// A schema table.
    Table,
    /// A schema view.
    View,
    /// A CTE of the query.
    Cte,
    /// A column of a relation in scope.
    Column,
    /// A table a foreign key links to one in scope, with the `ON` clause that joins them.
    Join,
    /// A function: one the schema defines, or a built-in of the dialect.
    Function,
    /// A keyword or a clause skeleton, whose detail is the snippet it inserts.
    Keyword,
    /// A result column an `ORDER BY` or `GROUP BY` key names by alias or position, whose
    /// detail is its select item.
    Result,
    /// A string the compared or written column holds: an enum label or a `CHECK` constant.
    Value,
}

/// One completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// What to insert: the name as SQL writes it, quoted when it must be.
    pub label: String,
    /// What it is.
    pub kind: CandidateKind,
    /// A relation's or a function's schema, the alias or table a column belongs to, a
    /// built-in function's first overload, or a keyword's snippet in LSP syntax.
    pub detail: Option<String>,
    /// A column's SQL type, when known.
    pub sql_type: Option<String>,
    /// Whether a column can be NULL, when known.
    pub nullable: Option<bool>,
    /// What the schema's `COMMENT` says of a table, view or column.
    pub description: Option<String>,
}

impl Candidate {
    pub(super) fn described(mut self, description: Option<&str>) -> Self {
        self.description = description.map(str::to_string);
        self
    }

    pub(super) fn column(
        label: &str,
        source: &str,
        sql_type: Option<&str>,
        nullability: Nullability,
    ) -> Self {
        Candidate {
            label: label.to_string(),
            kind: CandidateKind::Column,
            detail: (!source.is_empty()).then(|| source.to_string()),
            sql_type: sql_type.map(str::to_string),
            nullable: match nullability {
                Nullability::Nullable => Some(true),
                Nullability::NonNull => Some(false),
                Nullability::Unknown => None,
            },
            description: None,
        }
    }
}

/// What can be typed at a cursor.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Completions {
    /// Candidates matching the word before the cursor, at most `limit`: by prefix, and
    /// columns and CTEs also by subsequence.
    pub candidates: Vec<Candidate>,
    /// The bytes of the query a candidate replaces: the word before the cursor.
    pub replace: Range<usize>,
    /// Whether `limit` cut the list short.
    pub incomplete: bool,
}

/// What completes at byte `cursor` of `query`, which need not be finished or parse.
///
/// Costs O(length of the query) to read the context, then O(log N + k) for relations,
/// or the widths of the relations in scope for columns: never a function of how many
/// tables the schema has; after `JOIN`, also O(K + log F + k) per table in scope for the
/// tables its K foreign keys and the F of the schema link to it. After the columns, the
/// functions whose name starts with a typed word, O(log n + k) in each function catalog.
/// In `ORDER BY` and `GROUP BY`, the aliases and positions of the select list come first,
/// typed by one analysis of the statement before the clause. Then the keywords and clause
/// skeletons that fit there. In a string compared with a column or written to it, the
/// strings the column holds, and nothing else; nothing completes in a comment.
pub fn complete(
    query: &str,
    cursor: usize,
    dialect: &str,
    schema: Option<&SchemaData>,
    limit: usize,
) -> Completions {
    let (dialect, schema) = super::route(query, dialect, schema);
    let dialect = SqlDialect::from_name(dialect);
    let schema = schema.unwrap_or_else(|| crate::catalog::empty(dialect));
    let before = match query.get(..cursor).map(tokens) {
        Some(Ok(before)) => before,
        Some(Err(open)) if query[open..].starts_with('\'') => {
            return values(query, open..cursor, dialect, schema, limit);
        }
        _ => return Completions::default(),
    };
    let Some((context, prefix)) = context(&before, cursor) else {
        let replace = word(&before, cursor);
        let typed = &query[replace.clone()];
        let found = Completions {
            replace,
            ..Completions::default()
        };
        return with_keywords(found, &before, typed, dialect, limit);
    };
    let typed = &query[prefix.clone()];
    let mut ranked = Vec::new();
    let keys = match context {
        Context::Column(None) => {
            let scope = &before[..before.len() - usize::from(!prefix.is_empty())];
            result_keys(query, scope, dialect.name(), schema)
        }
        _ => None,
    };
    let only_keys = keys.as_ref().is_some_and(|keys| keys.only_results);
    if let Some(keys) = keys {
        ranked = keys.candidates(|label| matched(label, typed, schema).is_some());
    }
    let candidates = match context {
        Context::Column(_) if only_keys => Vec::new(),
        Context::Relation(qualifier, join, rows) => {
            let relations = match &qualifier {
                Some(qualifier) => schema.relations_with_prefix(typed, Some(qualifier), limit + 1),
                None => schema.visible_relations_with_prefix(typed, limit + 1),
            };
            let mut first = rustc_hash::FxHashSet::default();
            if qualifier.is_none() && rows && !join {
                let selected =
                    selected_columns(&before[..before.len() - usize::from(!prefix.is_empty())]);
                ranked = schema
                    .relations_with_columns(&selected, &relations, typed, limit + 1)
                    .into_iter()
                    .map(|(relation, _)| {
                        first.insert(relation.name.key);
                        relation_candidate(relation, schema, dialect)
                    })
                    .collect();
            }
            // `finish_ranked` would drop those `ranked` holds.
            let mut found: Vec<Candidate> = relations
                .into_iter()
                .filter(|relation| !first.contains(relation.name.key))
                .map(|relation| relation_candidate(relation, schema, dialect))
                .collect();
            if join {
                let scope = &before[..before.len() - usize::from(!prefix.is_empty())];
                found.extend(joins(scope, typed, schema, dialect, limit + 1));
            }
            if rows {
                found.extend(table_functions(typed, schema, dialect, limit + 1));
            }
            if qualifier.is_none() {
                found.extend(
                    ctes(&before)
                        .into_iter()
                        .filter(|name| matched(name, typed, schema).is_some())
                        .map(|name| Candidate {
                            label: name.to_string(),
                            kind: CandidateKind::Cte,
                            detail: None,
                            sql_type: None,
                            nullable: None,
                            description: None,
                        }),
                );
            }
            found
        }
        Context::Function => table_functions(typed, schema, dialect, limit + 1).collect(),
        Context::Column(qualifier) => {
            let mut probe = query[..prefix.start].to_string();
            probe.push_str(PLACEHOLDER);
            probe.push_str(after_word(typed, &query[cursor..]));
            let found = parse(&probe, dialect.name())
                .probe(schema)
                .unwrap_or_else(|| scanned_columns(query, &before, schema));
            let blank = qualifier.is_none() && typed.is_empty();
            if found.is_empty() && qualifier.is_none() && !blank && unscoped(query, &before, schema)
            {
                let found = finish(
                    everywhere(typed, schema, dialect, limit + 1)
                        .chain(functions(typed, schema, dialect, limit + 1))
                        .collect(),
                    typed,
                    schema,
                    prefix,
                    limit,
                );
                return with_keywords(found, &before, typed, dialect, limit);
            }
            let qualifier = qualifier.map(|q| q.trim_matches(['"', '`']).to_lowercase());
            let mut found: Vec<Candidate> = found
                .into_iter()
                .filter(|candidate| {
                    qualifier.is_none() || candidate.detail.as_deref() == qualifier.as_deref()
                })
                .filter(|candidate| matched(&candidate.label, typed, schema).is_some())
                .collect();
            // With nothing typed and several relations in scope, `alias.column` says whose it is.
            if blank && found.iter().any(|c| c.detail != found[0].detail) {
                let tokens = lex(query).unwrap_or_default();
                let quoted = quoted(&tokens);
                for candidate in &mut found {
                    if let Some(source) = &candidate.detail {
                        candidate.label =
                            format!("{}.{}", written(&quoted, source, dialect), candidate.label);
                    }
                }
            }
            if qualifier.is_none() && !typed.is_empty() {
                found.extend(functions(typed, schema, dialect, limit + 1));
            }
            found
        }
    };
    let found = finish_ranked(ranked, candidates, typed, schema, prefix, limit);
    with_keywords(found, &before, typed, dialect, limit)
}

/// `found`, then up to `limit` in all the keywords that fit after `before` and start with
/// `typed`, the word before the cursor.
fn with_keywords(
    mut found: Completions,
    before: &[Tok],
    typed: &str,
    dialect: SqlDialect,
    limit: usize,
) -> Completions {
    let scope = &before[..before.len() - usize::from(!typed.is_empty())];
    let mut fitting = keywords(scope, dialect).into_iter().filter(|(label, _)| {
        label
            .get(..typed.len())
            .is_some_and(|start| start.eq_ignore_ascii_case(typed))
    });
    let room = limit.saturating_sub(found.candidates.len());
    found.candidates.extend(
        fitting
            .by_ref()
            .take(room)
            .map(|(label, snippet)| Candidate {
                label: label.to_string(),
                kind: CandidateKind::Keyword,
                detail: snippet.map(str::to_string),
                sql_type: None,
                nullable: None,
                description: None,
            }),
    );
    found.incomplete |= fitting.next().is_some();
    found
}

/// A relation as a candidate.
fn relation_candidate(
    relation: RelationRef<'_>,
    schema: &SchemaData,
    dialect: SqlDialect,
) -> Candidate {
    Candidate {
        label: spelled(relation.name.name, dialect),
        kind: match relation.kind {
            RelationKind::View => CandidateKind::View,
            RelationKind::Table | RelationKind::Unknown => CandidateKind::Table,
        },
        detail: relation.name.schema.map(str::to_string),
        sql_type: None,
        nullable: None,
        description: (schema.source(relation.name.key))
            .and_then(|(_, source)| source.comment())
            .map(str::to_string),
    }
}

/// `ranked` in its own order, then the rest of `candidates` as [`finish`] orders them.
fn finish_ranked(
    ranked: Vec<Candidate>,
    candidates: Vec<Candidate>,
    typed: &str,
    schema: &SchemaData,
    replace: Range<usize>,
    limit: usize,
) -> Completions {
    let first: rustc_hash::FxHashSet<(&str, Option<&str>)> = ranked
        .iter()
        .map(|c| (c.label.as_str(), c.detail.as_deref()))
        .collect();
    let rest: Vec<Candidate> = candidates
        .into_iter()
        .filter(|c| !first.contains(&(c.label.as_str(), c.detail.as_deref())))
        .collect();
    let rest = finish(rest, typed, schema, replace, limit);
    let mut candidates = ranked;
    candidates.extend(rest.candidates);
    Completions {
        incomplete: rest.incomplete || candidates.len() > limit,
        candidates: candidates.into_iter().take(limit).collect(),
        replace: rest.replace,
    }
}

/// The unqualified names of the columns the select list before the trailing `FROM` of
/// `tokens` reads: the last part of a dotted name, not a function, an alias, a type after
/// `::`, a number or a keyword. Empty when the `FROM` follows no `SELECT` at its depth.
fn selected_columns(tokens: &[Tok]) -> Vec<&str> {
    let Some(from) = tokens
        .last()
        .filter(|t| t.text.eq_ignore_ascii_case("FROM"))
    else {
        return Vec::new();
    };
    let depth = from.depth;
    let Some(start) = tokens
        .iter()
        .rposition(|t| t.depth == depth && t.word && t.text.eq_ignore_ascii_case("SELECT"))
    else {
        return Vec::new();
    };
    let list = &tokens[start + 1..tokens.len() - 1];
    let mut found = Vec::new();
    let mut subquery = None;
    for (i, tok) in list.iter().enumerate() {
        // A subquery's names are its own.
        match subquery {
            Some(depth) if tok.depth > depth || tok.text != ")" => continue,
            Some(_) => {
                subquery = None;
                continue;
            }
            None if tok.text == "("
                && list
                    .get(i + 1)
                    .is_some_and(|t| t.text.eq_ignore_ascii_case("SELECT")) =>
            {
                subquery = Some(tok.depth);
                continue;
            }
            None => {}
        }
        let next = list.get(i + 1).map(|t| t.text.as_str());
        let prev = i.checked_sub(1).map(|i| &list[i]);
        let alias = prev.is_some_and(|p| {
            p.text.eq_ignore_ascii_case("AS")
                || p.text == ":"
                || p.text == ")"
                || (p.word && !SELECT_WORDS.iter().any(|w| p.text.eq_ignore_ascii_case(w)))
        });
        if !tok.word
            || alias
            || matches!(next, Some("(" | "."))
            || tok.text.starts_with(|c: char| c.is_ascii_digit())
            || SELECT_WORDS
                .iter()
                .any(|w| tok.text.eq_ignore_ascii_case(w))
        {
            continue;
        }
        found.push(tok.text.as_str());
    }
    found
}

/// Words of a select list that are no column, or after which a column may follow.
const SELECT_WORDS: [&str; 32] = [
    "SELECT",
    "DISTINCT",
    "ALL",
    "AS",
    "AND",
    "OR",
    "NOT",
    "IS",
    "NULL",
    "IN",
    "LIKE",
    "ILIKE",
    "BETWEEN",
    "CASE",
    "WHEN",
    "THEN",
    "ELSE",
    "END",
    "TRUE",
    "FALSE",
    "ON",
    "FILTER",
    "FROM",
    "WHERE",
    "INTERVAL",
    "OVER",
    "PARTITION",
    "ORDER",
    "BY",
    "ASC",
    "DESC",
    "EXISTS",
];

/// How `typed` matches `label`, both folded as the catalog folds names: 0 when the label
/// starts with it, 1 when each typed character starts a word of the label (after `_`),
/// follows the one before or is a `_` (`uid` and `u_i` find `user_id`), 2 as a subsequence
/// from the start of a word (`usd` finds `used_at`, `d` finds nothing); `None` for no
/// match. A word ends at `_` only, not at a change of case.
fn matched(label: &str, typed: &str, schema: &SchemaData) -> Option<u8> {
    let (label, typed) = (schema.fold_typed(label), schema.fold_typed(typed));
    if label.starts_with(&typed) {
        return Some(0);
    }
    let label: Vec<char> = label.chars().collect();
    let starts = |i: usize| i == 0 || label[i - 1] == '_';
    let mut at = 0;
    let mut prev = None;
    let words = typed.chars().all(|c| {
        let found = (at..label.len())
            .find(|&i| label[i] == c && (c == '_' || prev == Some(i.wrapping_sub(1)) || starts(i)));
        prev = found;
        at = found.map_or(label.len(), |i| i + 1);
        found.is_some()
    });
    if words {
        return Some(1);
    }
    let mut chars = typed.chars();
    let first = chars.next()?;
    let start = (0..label.len()).find(|&i| label[i] == first && starts(i))?;
    let mut rest = label[start + 1..].iter();
    chars.all(|c| rest.any(|&l| l == c)).then_some(2)
}

/// `candidates` in the order completion lists them, at most `limit`.
fn finish(
    mut candidates: Vec<Candidate>,
    typed: &str,
    schema: &SchemaData,
    replace: Range<usize>,
    limit: usize,
) -> Completions {
    // The schema's own relations before PostgreSQL's system catalogs, whose columns name
    // their relation `schema.name`.
    let builtin = |c: &Candidate| match (c.kind, c.detail.as_deref()) {
        (CandidateKind::Column, Some(detail)) => {
            detail.starts_with("pg_catalog.") || detail.starts_with("information_schema.")
        }
        (_, detail) => matches!(detail, Some("pg_catalog" | "information_schema")),
    };
    // A built-in function's detail is its first overload, `name(...)`.
    let signature = |c: &Candidate| {
        c.kind == CandidateKind::Function && c.detail.as_deref().is_some_and(|d| d.contains('('))
    };
    candidates.sort_by_cached_key(|c| {
        (
            c.kind != CandidateKind::Join,
            c.kind == CandidateKind::Function,
            builtin(c) || signature(c),
            matched(&c.label, typed, schema).unwrap_or(0),
            c.label.to_lowercase(),
            c.detail.clone(),
            c.label.clone(),
        )
    });
    // A table named twice without aliases offers each column twice, from the same source.
    candidates.dedup_by(|a, b| a.label == b.label && a.kind == b.kind && a.detail == b.detail);
    let incomplete = candidates.len() > limit;
    candidates.truncate(limit);
    Completions {
        candidates,
        replace,
        incomplete,
    }
}

/// Whether no relation is in scope at the end of `before`: no `FROM` or `JOIN` item of
/// `query` around it names one.
fn unscoped(query: &str, before: &[Tok], schema: &SchemaData) -> bool {
    lex(query)
        .is_some_and(|tokens| named_relations(&tokens, cursor_depth(before), schema).is_empty())
}

/// The columns of every table and view whose name starts with `typed`, at most `limit`,
/// each naming its relation: what a column completes to before the query has a `FROM`.
/// O(log C + k) in the catalog's column index.
fn everywhere<'a>(
    typed: &str,
    schema: &'a SchemaData,
    dialect: SqlDialect,
    limit: usize,
) -> impl Iterator<Item = Candidate> + 'a {
    schema
        .columns_with_prefix(typed, limit)
        .into_iter()
        .map(move |found| {
            let relation = match (found.qualified, found.relation.schema) {
                (true, Some(owner)) => format!(
                    "{}.{}",
                    spelled(owner, dialect),
                    spelled(found.relation.name, dialect)
                ),
                _ => spelled(found.relation.name, dialect),
            };
            match found.column {
                ColumnOf::Table(column) => Candidate::column(
                    &column.ident,
                    &relation,
                    Some(&column.sql_type),
                    Nullability::declared(column.not_null),
                ),
                ColumnOf::View(column) => Candidate::column(
                    &spelled(&column.name, dialect),
                    &relation,
                    column.sql_type.as_deref(),
                    column.nullability,
                ),
            }
        })
}

/// The functions whose name starts with `typed`, at most `limit` of each: the schema's, then
/// the dialect's built-ins. O(log n + k) in each catalog.
fn functions<'a>(
    typed: &'a str,
    schema: &'a SchemaData,
    dialect: SqlDialect,
    limit: usize,
) -> impl Iterator<Item = Candidate> + 'a {
    let defined = schema
        .functions_with_prefix(typed, None, limit)
        .into_iter()
        .map(move |function| Candidate {
            label: spelled(function.name, dialect),
            kind: CandidateKind::Function,
            detail: function.schema.map(str::to_string),
            sql_type: None,
            nullable: None,
            description: None,
        });
    let builtin = crate::signatures::with_prefix(dialect, typed)
        .take(limit)
        .map(|overloads| builtin(&overloads.iter().collect::<Vec<_>>()));
    defined.chain(builtin)
}

/// The dialect's built-in functions whose name starts with `typed` and that return rows, at
/// most `limit`, each with its first such overload. O(log n + m) in the function catalog,
/// for the m names that start with `typed`.
fn table_functions<'a>(
    typed: &'a str,
    schema: &'a SchemaData,
    dialect: SqlDialect,
    limit: usize,
) -> impl Iterator<Item = Candidate> + 'a {
    let rows = |s: &&Signature| {
        ["setof ", "TABLE", "record"]
            .iter()
            .any(|kind| s.returns.starts_with(kind))
    };
    let defined = schema
        .functions_with_prefix(typed, None, limit)
        .into_iter()
        .filter(|function| schema.returns_rows(function.key))
        .map(move |function| Candidate {
            label: spelled(function.name, dialect),
            kind: CandidateKind::Function,
            detail: function.schema.map(str::to_string),
            sql_type: None,
            nullable: None,
            description: None,
        });
    let builtin = crate::signatures::with_prefix(dialect, typed)
        .filter(move |overloads| overloads.iter().any(|s| rows(&s)))
        .take(limit)
        .map(move |overloads| builtin(&overloads.iter().filter(rows).collect::<Vec<_>>()));
    (!typed.is_empty())
        .then(|| defined.chain(builtin))
        .into_iter()
        .flatten()
}

/// A built-in function, its first overload as detail.
fn builtin(overloads: &[&Signature]) -> Candidate {
    Candidate {
        label: overloads[0].name.to_string(),
        kind: CandidateKind::Function,
        detail: Some(match overloads.len() {
            1 => overloads[0].label.to_string(),
            n => format!("{} (+{} more)", overloads[0].label, n - 1),
        }),
        sql_type: None,
        nullable: None,
        description: None,
    }
}

/// What the cursor stands for; the qualifier is the schema of a relation, the alias or
/// table of a column.
enum Context {
    /// Also whether it follows `JOIN`, and whether a table function can go there: in `FROM`
    /// or after `JOIN`, unqualified.
    Relation(Option<String>, bool, bool),
    /// After `LATERAL`, where only a function or a subquery can go.
    Function,
    Column(Option<String>),
}

/// Clauses whose items are relations.
pub(super) const RELATION_CLAUSES: [&str; 5] = ["FROM", "JOIN", "UPDATE", "INTO", "TABLE"];
/// Clauses whose items are expressions over columns.
pub(super) const COLUMN_CLAUSES: [&str; 8] = [
    "SELECT",
    "WHERE",
    "ON",
    "BY",
    "HAVING",
    "SET",
    "RETURNING",
    "DISTINCT",
];
/// Words after which an expression starts.
const OPERATOR_WORDS: [&str; 10] = [
    "AND", "OR", "NOT", "WHEN", "THEN", "ELSE", "IN", "LIKE", "ILIKE", "BETWEEN",
];

/// Whether `tok` ends an expression: a name, a literal, a placeholder or `)`.
pub(super) fn ends_item(tok: &Tok) -> bool {
    let starts = |words: &[&str]| words.iter().any(|w| tok.text.eq_ignore_ascii_case(w));
    if tok.word {
        return !starts(&COLUMN_CLAUSES) && !starts(&OPERATOR_WORDS);
    }
    matches!(tok.text.as_str(), ")" | "?") || tok.text.starts_with('\'')
}

/// The context of the cursor at the end of `tokens`, and the bytes of the word it is in.
fn context(tokens: &[Tok], cursor: usize) -> Option<(Context, Range<usize>)> {
    let prefix = word(tokens, cursor);
    let mut end = tokens.len() - usize::from(!prefix.is_empty());
    let qualifier = match end.checked_sub(2).map(|i| (&tokens[i], &tokens[i + 1])) {
        Some((name, dot)) if name.word && dot.text == "." => {
            end -= 2;
            // Quotes stay: the catalog keeps the case of a quoted schema and folds the rest.
            Some(name.text.clone())
        }
        _ => None,
    };
    let depth = cursor_depth(tokens);
    let prev = end.checked_sub(1).map(|i| &tokens[i]);
    let (clause, crossed) = clause(&tokens[..end], depth)?;
    let is = |tok: Option<&Tok>, words: &[&str]| {
        tok.is_some_and(|tok| tok.word && words.iter().any(|w| tok.text.eq_ignore_ascii_case(w)))
    };
    let context = if RELATION_CLAUSES
        .iter()
        .any(|w| clause.eq_ignore_ascii_case(w))
    {
        let rows = qualifier.is_none()
            && ["FROM", "JOIN"]
                .iter()
                .any(|w| clause.eq_ignore_ascii_case(w));
        if !crossed && rows && is(prev, &["LATERAL"]) {
            return Some((Context::Function, prefix));
        }
        if crossed || !(is(prev, &RELATION_CLAUSES) || prev.is_some_and(|tok| tok.text == ",")) {
            return None;
        }
        let join = qualifier.is_none() && is(prev, &["JOIN"]);
        let deleted =
            is(prev, &["FROM"]) && is(end.checked_sub(2).map(|i| &tokens[i]), &["DELETE"]);
        let rows = rows && !deleted;
        Context::Relation(qualifier, join, rows)
    } else {
        if prev.is_some_and(ends_item) {
            return None;
        }
        Context::Column(qualifier)
    };
    Some((context, prefix))
}

/// The bytes of the word that ends at `cursor`, the last of `tokens`, or `cursor..cursor`.
fn word(tokens: &[Tok], cursor: usize) -> Range<usize> {
    match tokens.last() {
        Some(last) if last.word && last.span.end == cursor => last.span.clone(),
        _ => cursor..cursor,
    }
}

/// The nearest clause keyword before the end of `tokens` at `depth` or around it, and
/// whether a `(` lies between.
fn clause(tokens: &[Tok], mut depth: usize) -> Option<(&str, bool)> {
    let mut crossed = false;
    for tok in tokens.iter().rev() {
        if tok.depth > depth || (tok.depth == depth && tok.text == "(") {
            continue;
        }
        if tok.text == "(" {
            crossed = true;
            depth = tok.depth;
            continue;
        }
        if tok.word && tok.text.eq_ignore_ascii_case("VALUES") {
            return None;
        }
        if tok.word
            && RELATION_CLAUSES
                .iter()
                .chain(&COLUMN_CLAUSES)
                .any(|w| tok.text.eq_ignore_ascii_case(w))
        {
            return Some((&tok.text, crossed));
        }
    }
    None
}

/// The names of the CTEs `WITH [RECURSIVE] name [(columns)] AS [[NOT] MATERIALIZED] (` and
/// `, name ... AS (` declare.
fn ctes(tokens: &[Tok]) -> Vec<&str> {
    let is = |at: usize, word: &str| {
        tokens
            .get(at)
            .is_some_and(|t| t.text.eq_ignore_ascii_case(word))
    };
    let mut close = vec![tokens.len(); tokens.len()];
    let mut open = Vec::new();
    for (at, tok) in tokens.iter().enumerate() {
        match tok.text.as_str() {
            "(" => open.push(at),
            ")" => {
                if let Some(start) = open.pop() {
                    close[start] = at;
                }
            }
            _ => {}
        }
    }
    let mut found = Vec::new();
    for (at, tok) in tokens.iter().enumerate() {
        if !(tok.text.eq_ignore_ascii_case("WITH") || tok.text == ",") {
            continue;
        }
        let name = at + 1 + usize::from(is(at + 1, "RECURSIVE") && is(at, "WITH"));
        if !tokens.get(name).is_some_and(|t| t.word) {
            continue;
        }
        let mut next = name + 1;
        if is(next, "(") {
            next = close[next] + 1;
        }
        if !is(next, "AS") {
            continue;
        }
        next += 1 + usize::from(is(next + 1, "NOT"));
        next += usize::from(is(next, "MATERIALIZED"));
        if is(next, "(") {
            found.push(tokens[name].text.as_str());
        }
    }
    found
}

/// The tables a foreign key links to those the `FROM` and `JOIN` items of `scope` name,
/// whose name starts with `typed`, each with the `ON` clause joining it: at most `limit`.
/// A table whose name is already a qualifier in scope is left out, since its `ON` clause
/// would be ambiguous.
fn joins(
    scope: &[Tok],
    typed: &str,
    schema: &SchemaData,
    dialect: SqlDialect,
    limit: usize,
) -> Vec<Candidate> {
    let in_scope = named_relations(scope, cursor_depth(scope), schema);
    let qualifiers: Vec<String> = in_scope
        .iter()
        .map(|(_, alias, name)| alias.unwrap_or(name).to_lowercase())
        .collect();
    let mut found = Vec::new();
    for (name, alias, written) in &in_scope {
        let qualifier = alias.unwrap_or(written);
        for join in schema.joins_with_prefix(name, typed, limit - found.len()) {
            let table = match join.table.schema {
                Some(owner) if schema.table_id(join.table.name) != Some(join.table.key) => {
                    format!(
                        "{}.{}",
                        spelled(owner, dialect),
                        spelled(join.table.name, dialect)
                    )
                }
                _ => spelled(join.table.name, dialect),
            };
            if qualifiers.contains(&table.to_lowercase()) {
                continue;
            }
            let on: Vec<String> = join
                .pairs
                .iter()
                .map(|(theirs, ours)| {
                    format!(
                        "{table}.{} = {qualifier}.{}",
                        spelled(theirs, dialect),
                        spelled(ours, dialect)
                    )
                })
                .collect();
            found.push(Candidate {
                label: format!("{table} ON {}", on.join(" AND ")),
                kind: CandidateKind::Join,
                detail: join.table.schema.map(str::to_string),
                sql_type: None,
                nullable: None,
                description: (schema.source(join.table.key))
                    .and_then(|(_, source)| source.comment())
                    .map(str::to_string),
            });
        }
    }
    found
}

/// The columns of the schema relations the `FROM` and `JOIN` items around the cursor name,
/// read from the tokens: what stands in when the query does not parse.
fn scanned_columns(query: &str, before: &[Tok], schema: &SchemaData) -> Vec<Candidate> {
    let Some(tokens) = lex(query) else {
        return Vec::new();
    };
    let mut found = Vec::new();
    for (name, alias, written) in named_relations(&tokens, cursor_depth(before), schema) {
        let alias = match alias {
            Some(alias) => alias.to_lowercase(),
            None => schema.fold_typed(written),
        };
        let source = schema.source(&name).map(|(_, source)| source);
        let described = |at: usize| source.and_then(|source| source.column_comment(at));
        match schema.columns_of(&name) {
            Some(Columns::Table(columns)) => {
                found.extend(columns.iter().enumerate().map(|(at, col)| {
                    Candidate::column(
                        &col.ident,
                        &alias,
                        Some(&col.sql_type),
                        Nullability::declared(col.not_null),
                    )
                    .described(described(at))
                }));
            }
            Some(Columns::View(columns)) => {
                found.extend(columns.iter().enumerate().map(|(at, col)| {
                    Candidate::column(&col.name, &alias, col.sql_type.as_deref(), col.nullability)
                        .described(described(at))
                }));
            }
            None => {}
        }
    }
    found
}

/// The relations the `FROM` and `JOIN` items of `tokens` at `depth` or around it name: the
/// name, folded and dotted, then the alias and the last part of the name as written.
fn named_relations<'t>(
    tokens: &'t [Tok],
    depth: usize,
    schema: &SchemaData,
) -> Vec<(String, Option<&'t str>, &'t str)> {
    let mut found = Vec::new();
    let mut i = 0;
    let mut in_relations = false;
    while i < tokens.len() {
        let tok = &tokens[i];
        i += 1;
        if tok.depth > depth {
            continue;
        }
        let keyword =
            |words: &[&str]| tok.word && words.iter().any(|w| tok.text.eq_ignore_ascii_case(w));
        if keyword(&RELATION_CLAUSES) {
            in_relations = true;
        } else if !(in_relations && tok.text == ",") {
            in_relations &= !(keyword(&COLUMN_CLAUSES) || is_keyword(&tok.text));
            continue;
        }
        let mut name = Vec::new();
        let mut written = "";
        while let Some(part) = tokens
            .get(i)
            .filter(|part| part.word && !is_keyword(&part.text))
        {
            name.push(schema.fold_typed(&part.text));
            written = &part.text;
            i += 1;
            if tokens.get(i).is_none_or(|dot| dot.text != ".") {
                break;
            }
            i += 1;
        }
        if name.is_empty() {
            continue;
        }
        if tokens
            .get(i)
            .is_some_and(|tok| tok.text.eq_ignore_ascii_case("AS"))
        {
            i += 1;
        }
        let alias = tokens
            .get(i)
            .filter(|tok| tok.word && !is_keyword(&tok.text))
            .map(|tok| tok.text.as_str());
        i += usize::from(alias.is_some());
        found.push((name.join("."), alias, written));
    }
    found
}

/// Whether `word` is a keyword that can follow a `FROM` item, so it is no alias.
pub(super) fn is_keyword(word: &str) -> bool {
    [
        "WHERE",
        "JOIN",
        "INNER",
        "LEFT",
        "RIGHT",
        "FULL",
        "CROSS",
        "ON",
        "USING",
        "TABLESAMPLE",
        "GROUP",
        "ORDER",
        "HAVING",
        "LIMIT",
        "SET",
        "RETURNING",
        "UNION",
        "NATURAL",
        "WINDOW",
        "VALUES",
        "SELECT",
        "DEFAULT",
        "OFFSET",
        "FETCH",
        "FOR",
        "LATERAL",
    ]
    .iter()
    .any(|w| word.eq_ignore_ascii_case(w))
}

/// How the query writes the relation a column `source` names, which [`Source`] keeps folded:
/// `"Order"` for the reference `order`.
///
/// [`Source`]: super::scope::Source
fn written(quoted: &HashMap<String, &str>, source: &str, dialect: SqlDialect) -> String {
    quoted
        .get(source)
        .map_or_else(|| spelled(source, dialect), |text| (*text).to_string())
}

/// The quoted names of the relations `tokens` read, by their folded text; the first
/// spelling of each.
fn quoted(tokens: &[Tok]) -> HashMap<String, &str> {
    let mut found = HashMap::new();
    let names = super::definition::relation_names(tokens).map(|at| &tokens[at]);
    for tok in names.filter(|tok| tok.text.starts_with(['"', '`'])) {
        found
            .entry(tok.text.trim_matches(['"', '`']).to_lowercase())
            .or_insert(tok.text.as_str());
    }
    found
}

/// `name` as a query writes it: double-quoted in PostgreSQL when folding would change it.
fn spelled(name: &str, dialect: SqlDialect) -> String {
    let plain = name.starts_with(|c: char| c.is_ascii_lowercase() || c == '_')
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_' || c == '$');
    if dialect == SqlDialect::Postgres && !plain {
        format!("\"{}\"", name.replace('"', "\"\""))
    } else {
        name.to_string()
    }
}

/// Open parentheses before the end of `tokens`.
fn cursor_depth(tokens: &[Tok]) -> usize {
    tokens
        .last()
        .map_or(0, |tok| tok.depth + usize::from(tok.text == "("))
}

/// `rest`, the query after the cursor, past the rest of the word `typed` ends with: up to
/// the closing quote of a quoted word, also of one that starts at the cursor.
fn after_word<'q>(typed: &str, rest: &'q str) -> &'q str {
    let quote = |text: &str| text.chars().next().filter(|c| matches!(c, '"' | '`'));
    let open = quote(typed).filter(|&q| typed.len() == 1 || !typed.ends_with(q));
    match quote(rest).filter(|_| typed.is_empty()).or(open) {
        Some(q) => {
            let quoted = rest
                .strip_prefix(q)
                .filter(|_| typed.is_empty())
                .unwrap_or(rest);
            quoted.split_once(q).map_or("", |(_, after)| after)
        }
        None => rest.trim_start_matches(is_word),
    }
}

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

/// A token of the query: a word (name or keyword, quoted or not), a string literal or one
/// punctuation char.
pub(super) struct Tok {
    pub(super) text: String,
    pub(super) word: bool,
    pub(super) span: Range<usize>,
    /// Open parentheses before it; a `(` and its `)` count the outer level.
    pub(super) depth: usize,
}

/// The strings the column a string literal is compared with or written to holds, for a
/// cursor in that literal: `typed` spans what it holds so far, after its opening quote.
fn values(
    query: &str,
    typed: Range<usize>,
    dialect: SqlDialect,
    schema: &SchemaData,
    limit: usize,
) -> Completions {
    let replace = typed.start + 1..typed.end;
    let before = &query[..typed.start];
    let rest = &query[typed.end..];
    let probe = |after: &str| {
        parse(&format!("{before}'{PLACEHOLDER}'{after}"), dialect.name()).probe(schema)
    };
    // What follows the string may not parse yet: then only the parentheses it is in close.
    let probed = string_end(rest)
        .and_then(|end| probe(&rest[end..]))
        .or_else(|| probe(&")".repeat(lex(before).map_or(0, |t| cursor_depth(&t)))));
    let typed = &query[replace.clone()];
    let mut candidates: Vec<Candidate> = probed
        .unwrap_or_default()
        .into_iter()
        .filter(|candidate| candidate.label.starts_with(typed))
        .collect();
    let incomplete = candidates.len() > limit;
    candidates.truncate(limit);
    Completions {
        candidates,
        replace,
        incomplete,
    }
}

/// The tokens of `text`, without comments; `None` when `text` ends inside a
/// string or a comment. A quoted name left open at the end is a word.
pub(super) fn lex(text: &str) -> Option<Vec<Tok>> {
    tokens(text).ok()
}

/// The bytes of `rest`, which follows a string's opening quote, up to and including its
/// closing one; a doubled quote is part of the string.
fn string_end(rest: &str) -> Option<usize> {
    let mut at = 0;
    loop {
        at += rest[at..].find('\'')? + 1;
        if !rest[at..].starts_with('\'') {
            return Some(at);
        }
        at += 1;
    }
}

/// [`lex`], or where the string or comment that `text` ends inside starts.
fn tokens(text: &str) -> Result<Vec<Tok>, usize> {
    let mut tokens = Vec::new();
    let mut depth = 0usize;
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let rest = &text[start..];
        let skip_to = |end: Option<usize>| end.map(|end| start + end);
        let end = if c.is_whitespace() {
            continue;
        } else if rest.starts_with("--") {
            skip_to(rest.find('\n').map(|n| n + 1))
        } else if rest.starts_with("/*") {
            skip_to(rest.find("*/").map(|n| n + 2))
        } else if c == '\'' {
            let end = skip_to(string_end(&rest[1..]).map(|n| n + 1)).ok_or(start)?;
            tokens.push(Tok {
                text: text[start..end].to_string(),
                word: false,
                span: start..end,
                depth,
            });
            Some(end)
        } else if c == '"' || c == '`' {
            let end = rest[1..].find(c).map_or(text.len(), |n| start + n + 2);
            tokens.push(Tok {
                text: text[start..end].to_string(),
                word: true,
                span: start..end,
                depth,
            });
            Some(end)
        } else if is_word(c) {
            let end = rest.find(|c| !is_word(c)).map_or(text.len(), |n| start + n);
            tokens.push(Tok {
                text: text[start..end].to_string(),
                word: true,
                span: start..end,
                depth,
            });
            Some(end)
        } else {
            if c == ')' {
                depth = depth.saturating_sub(1);
            }
            tokens.push(Tok {
                text: c.to_string(),
                word: false,
                span: start..start + c.len_utf8(),
                depth,
            });
            if c == '(' {
                depth += 1;
            }
            Some(start + c.len_utf8())
        };
        let end = end.ok_or(start)?;
        while chars.peek().is_some_and(|&(at, _)| at < end) {
            chars.next();
        }
    }
    Ok(tokens)
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use crate::catalog::{load, Catalog};

    const SCHEMA: &str =
        "CREATE TABLE users (id INTEGER PRIMARY KEY, name TEXT, email TEXT NOT NULL);
        CREATE TABLE orders (id INTEGER PRIMARY KEY, user_id INTEGER, total NUMERIC);
        CREATE VIEW user_names AS SELECT id, name FROM users;
        CREATE TABLE legacy (LIKE missing);";

    /// The labels completing at the `|` of `sql`, as `label:detail`, functions and keywords
    /// left out.
    fn labels(sql: &str, catalog: &Catalog, dialect: &str) -> Vec<String> {
        let cursor = sql.find('|').expect("a cursor");
        let sql = sql.replacen('|', "", 1);
        let found = complete(&sql, cursor, dialect, Some(catalog), 50);
        assert!(
            found.candidates.is_empty() || found.replace.end == cursor,
            "{sql}"
        );
        found
            .candidates
            .iter()
            .filter(|c| !matches!(c.kind, CandidateKind::Function | CandidateKind::Keyword))
            .map(|c| format!("{}:{}", c.label, c.detail.as_deref().unwrap_or("")))
            .collect()
    }

    fn pg(sql: &str) -> Vec<String> {
        labels(sql, &load(SCHEMA, "postgres").0, "postgres")
    }

    #[test]
    fn relations() {
        assert_eq!(
            pg("SELECT * FROM us|"),
            ["user_names:public", "users:public"]
        );
        assert_eq!(pg("SELECT * FROM users u JOIN o|"), ["orders:public"]);
        assert_eq!(pg("SELECT * FROM users, ord|"), ["orders:public"]);
        assert_eq!(pg("SELECT * FROM public.or|"), ["orders:public"]);
        assert_eq!(pg("UPDATE ord| SET total = 1"), ["orders:public"]);
        assert_eq!(pg("INSERT INTO leg| VALUES (1)"), ["legacy:public"]);
        assert_eq!(
            pg("WITH recent AS (SELECT 1) SELECT * FROM re|"),
            ["recent:"]
        );
    }

    #[test]
    fn joins_on_foreign_keys_come_first() {
        let catalog = load(
            "CREATE TABLE users (id INT PRIMARY KEY, manager_id INT REFERENCES users);
            CREATE TABLE orders (id INT PRIMARY KEY, user_id INT REFERENCES users (id));
            CREATE TABLE items (order_id INT, line INT, PRIMARY KEY (order_id, line),
                FOREIGN KEY (order_id) REFERENCES orders);
            CREATE TABLE notes (order_id INT, line INT,
                FOREIGN KEY (order_id, line) REFERENCES items (order_id, line));
            CREATE SCHEMA billing;
            CREATE TABLE billing.invoices (id INT, order_id INT REFERENCES orders);",
            "postgres",
        )
        .0;
        let pg = |sql: &str| labels(sql, &catalog, "postgres");
        assert_eq!(
            pg("SELECT * FROM orders o JOIN |")[..4],
            [
                "billing.invoices ON billing.invoices.order_id = o.id:billing",
                "items ON items.order_id = o.id:public",
                "users ON users.id = o.user_id:public",
                "items:public",
            ]
        );
        assert_eq!(
            pg("SELECT * FROM orders JOIN us|"),
            ["users ON users.id = orders.user_id:public", "users:public"]
        );
        assert_eq!(
            pg("SELECT * FROM items i JOIN no|"),
            [
                "notes ON notes.order_id = i.order_id AND notes.line = i.line:public",
                "notes:public"
            ]
        );
        assert_eq!(
            pg("SELECT * FROM users JOIN orders o ON o.user_id = users.id JOIN us|"),
            ["users:public"],
            "a name already in scope makes its ON clause ambiguous"
        );
        assert_eq!(
            pg("SELECT * FROM users u JOIN us|"),
            [
                "users ON users.id = u.manager_id:public",
                "users ON users.manager_id = u.id:public",
                "users:public"
            ]
        );
        assert_eq!(pg("SELECT * FROM orders o, us|"), ["users:public"]);
        assert_eq!(
            pg("SELECT * FROM orders o JOIN public.us|"),
            ["users:public"]
        );
    }

    #[test]
    fn schema_relations_come_before_system_catalogs() {
        let found = pg("SELECT * FROM |");
        assert_eq!(
            found[..4],
            [
                "legacy:public",
                "orders:public",
                "user_names:public",
                "users:public"
            ]
        );
        assert!(found[4..]
            .iter()
            .all(|label| label.ends_with(":pg_catalog")));
    }

    #[test]
    fn qualified_columns() {
        assert_eq!(pg("SELECT u.| FROM users u"), ["email:u", "id:u", "name:u"]);
        assert_eq!(pg("SELECT u.na| FROM users u"), ["name:u"]);
        assert_eq!(pg("SELECT users.e| FROM users"), ["email:users"]);
        assert_eq!(
            pg("SELECT o.| FROM users u JOIN orders o ON u.id = o.user_id"),
            ["id:o", "total:o", "user_id:o"]
        );
        assert_eq!(pg("SELECT v.| FROM user_names v"), ["id:v", "name:v"]);
    }

    #[test]
    fn unqualified_columns_in_each_clause() {
        let both = ["o.id:o", "o.total:o", "o.user_id:o", "u.id:u"];
        let from = "FROM users u JOIN orders o ON u.id = o.user_id";
        assert_eq!(pg(&format!("SELECT u.name, | {from}"))[..1], ["o.id:o"]);
        assert_eq!(
            pg(&format!("SELECT * {from} WHERE i|")),
            ["id:o", "id:u", "user_id:o"]
        );
        assert_eq!(
            pg(&format!("SELECT * {from} WHERE u.id = 1 AND t|")),
            ["total:o"]
        );
        let keyed = pg(&format!("SELECT * {from} ORDER BY |"));
        let columns = keyed
            .iter()
            .skip_while(|c| c.starts_with(|c: char| c.is_ascii_digit()));
        assert_eq!(columns.take(1).collect::<Vec<_>>(), ["o.id:o"]);
        assert_eq!(
            pg(&format!("SELECT count(*) {from} GROUP BY u|")),
            ["user_id:o"]
        );
        assert_eq!(
            pg(&format!("SELECT * {from} WHERE |")),
            [
                "o.id:o",
                "o.total:o",
                "o.user_id:o",
                "u.email:u",
                "u.id:u",
                "u.name:u"
            ]
        );
        assert_eq!(
            pg("SELECT * FROM users WHERE |"),
            ["email:users", "id:users", "name:users"],
            "one relation in scope: its columns need no qualifier"
        );
        assert_eq!(
            pg("SELECT * FROM users u JOIN orders o ON |")
                .into_iter()
                .filter(|l| !l.contains("name") && !l.contains("email"))
                .collect::<Vec<_>>(),
            both
        );
        assert_eq!(pg("UPDATE users SET na| = 'x'"), ["name:users"]);
        assert_eq!(
            pg("INSERT INTO orders (total) VALUES (1) RETURNING us|"),
            ["user_id:orders"]
        );
    }

    #[test]
    fn half_written_queries() {
        assert_eq!(
            pg("SELECT o.| FROM users u JOIN orders o ON u.id ="),
            ["id:o", "total:o", "user_id:o"]
        );
        assert_eq!(pg("SELECT u.na| FROM users u WHERE"), ["name:u"]);
        assert_eq!(pg("SELECT id, | FROM users WHERE id IN (").len(), 3);
        assert!(pg("SELECT |").is_empty(), "no FROM: no columns");
        assert!(pg("SELECT l.| FROM legacy l").is_empty(), "unknown shape");
    }

    #[test]
    fn cte_and_subquery_scope() {
        assert_eq!(
            pg("WITH recent AS (SELECT id AS rid FROM orders) SELECT r.| FROM recent r"),
            ["rid:r"]
        );
        assert_eq!(
            pg("SELECT s.| FROM (SELECT id, total AS amount FROM orders) s"),
            ["amount:s", "id:s"]
        );
        assert_eq!(
            pg("SELECT * FROM users u WHERE EXISTS (SELECT 1 FROM orders o WHERE o.user_id = u.|)"),
            ["email:u", "id:u", "name:u"]
        );
        assert_eq!(
            pg("SELECT * FROM users JOIN orders USING (id) WHERE tot|"),
            ["total:orders"]
        );
    }

    #[test]
    fn nothing_completes() {
        for sql in [
            "SELECT 'us|' FROM users",
            "SELECT 1 -- us|",
            "SELECT * FROM users u|",
            "SELECT * FROM users AS |",
            "SELECT name | FROM users",
            "SELECT count(*) | FROM users",
            "SELECT * FROM (|",
            "INSERT INTO users VALUES (|",
            "us|",
        ] {
            assert!(pg(sql).is_empty(), "{sql}");
        }
    }

    #[test]
    fn candidates_carry_type_and_nullability() {
        let catalog = load(SCHEMA, "postgres").0;
        let found = complete("SELECT u. FROM users u", 9, "postgres", Some(&catalog), 50);
        let email = &found.candidates[0];
        assert_eq!(
            (email.sql_type.as_deref(), email.nullable, email.kind),
            (Some("TEXT"), Some(false), CandidateKind::Column)
        );
        assert_eq!(found.candidates[2].nullable, Some(true));
        let views = complete("SELECT * FROM user_n", 20, "postgres", Some(&catalog), 50);
        assert_eq!(views.candidates[0].kind, CandidateKind::View);
    }

    #[test]
    fn limit_marks_the_list_incomplete() {
        let catalog = load(SCHEMA, "postgres").0;
        let found = complete("SELECT u. FROM users u", 9, "postgres", Some(&catalog), 2);
        assert_eq!((found.candidates.len(), found.incomplete), (2, true));
        let found = complete("SELECT u. FROM users u", 9, "postgres", Some(&catalog), 3);
        assert!(!found.incomplete);
    }

    #[test]
    fn quoted_names() {
        let catalog = load(
            r#"CREATE TABLE "UserLog" ("Kind" TEXT, at INT); CREATE TABLE users (id INT);"#,
            "postgres",
        )
        .0;
        assert_eq!(
            labels(r#"SELECT * FROM "Us|"#, &catalog, "postgres"),
            [r#""UserLog":public"#]
        );
        assert_eq!(
            labels(r#"SELECT l.| FROM "UserLog" l"#, &catalog, "postgres"),
            [r#""Kind":l"#, "at:l"]
        );
        assert_eq!(
            labels(
                r#"SELECT * FROM "UserLog" l JOIN users u ON u.id = l.at WHERE |"#,
                &catalog,
                "postgres"
            ),
            [r#"l."Kind":l"#, "l.at:l", "u.id:u"]
        );
    }

    #[test]
    fn mysql_and_sqlite() {
        for dialect in ["mysql", "sqlite"] {
            let catalog = load(
                "CREATE TABLE Users (id INTEGER PRIMARY KEY, Name TEXT); CREATE TABLE orders (id INTEGER, user_id INTEGER);",
                dialect,
            )
            .0;
            let complete = |sql: &str| labels(sql, &catalog, dialect);
            assert_eq!(complete("SELECT * FROM US|"), ["users:"], "{dialect}");
            assert_eq!(
                complete("SELECT u.| FROM Users u"),
                ["id:u", "Name:u"],
                "{dialect}"
            );
            assert_eq!(
                complete("SELECT * FROM Users u JOIN orders o ON o.user_id = u.|"),
                ["id:u", "Name:u"],
                "{dialect}"
            );
            assert_eq!(
                complete("SELECT n| FROM Users"),
                ["Name:users"],
                "{dialect}"
            );
        }
    }

    /// Completion looks up the relations in scope by name and walks only the matches of a
    /// prefix: the catalog entries it reaches are as many at 50, 540 and 5000 tables.
    #[test]
    fn work_does_not_depend_on_the_number_of_tables() {
        let queries = [
            ("SELECT * FROM t1|", 5),
            ("SELECT * FROM app.t1|", 5),
            ("SELECT u.| FROM users u JOIN t7 x ON x.id = u.id", 50),
            (
                "SELECT * FROM users u JOIN t7 x ON x.id = u.id WHERE n|",
                50,
            ),
            ("SELECT o.| FROM users u JOIN t7 o ON", 50),
            ("SELECT * FROM users u JOIN t1|", 5),
            ("SELECT * FROM t7 x JOIN |", 5),
            ("SELECT no|", 5),
            ("SELECT note, user_id FROM |", 5),
            ("SELECT name, x.note FROM |", 5),
            ("SELECT id FROM zz|", 5),
            ("SELECT code FROM |", 5),
        ];
        let runs: Vec<Vec<(usize, Vec<String>)>> = [50, 540, 5000]
            .into_iter()
            .map(|tables| {
                let mut sql = String::from("CREATE SCHEMA app; SET search_path TO app, public;\n");
                sql += "CREATE TABLE users (id INT PRIMARY KEY, name TEXT);\n";
                for i in 0..tables {
                    sql += &format!(
                        "CREATE TABLE t{i} (id INT, note TEXT, user_id INT REFERENCES users);
                        CREATE TABLE hidden.h{i} (code INT);\n"
                    );
                }
                let catalog = load(&sql, "postgres").0;
                queries
                    .iter()
                    .map(|(query, limit)| {
                        let cursor = query.find('|').unwrap();
                        let query = query.replacen('|', "", 1);
                        let mut found = Completions::default();
                        let visited = crate::catalog::visited(|| {
                            found = complete(&query, cursor, "postgres", Some(&catalog), *limit);
                        });
                        let labels = found.candidates.into_iter().map(|c| c.label).collect();
                        (visited, labels)
                    })
                    .collect()
            })
            .collect();
        let counts = |run: &[(usize, Vec<String>)]| -> Vec<(usize, usize)> {
            run.iter()
                .map(|(visited, labels)| (*visited, labels.len()))
                .collect()
        };
        assert_eq!(counts(&runs[0]), counts(&runs[1]));
        assert_eq!(counts(&runs[1]), counts(&runs[2]));
        assert_eq!(runs[2][0].1.len(), 5);
        assert_eq!(runs[2][2].1, ["id", "name"]);
        assert_eq!(
            runs[2][5].1[..2],
            ["t1 ON t1.user_id = u.id", "t10 ON t10.user_id = u.id"]
        );
        assert_eq!(runs[2][6].1[0], "users ON users.id = x.user_id");
        assert_eq!(runs[2][7].1, ["note", "note", "note", "note", "note"]);
        assert_eq!(runs[2][8].1, ["t0", "t1", "t10", "t100", "t1000"]);
        assert_eq!(runs[2][9].1[..2], ["t0", "t1"]);
        assert!(runs[2][10].1.is_empty());
        assert_eq!(
            runs[2][11].1[0], "t0",
            "no relation on the path has the column"
        );
        assert!(
            runs[2].iter().all(|(visited, _)| *visited <= 64),
            "{:?}",
            runs[2]
        );
    }

    #[test]
    fn a_query_that_does_not_parse_completes_from_its_tokens() {
        assert_eq!(
            pg("SELECT | FROM user_names WHERE ("),
            ["id:user_names", "name:user_names"]
        );
        assert_eq!(
            pg("SELECT | FROM users WHERE id IN (SELECT 1 FROM orders) AND ("),
            ["email:users", "id:users", "name:users"]
        );
        assert_eq!(
            pg("SELECT | FROM public.users AS u, orders o WHERE ("),
            [
                "o.id:o",
                "o.total:o",
                "o.user_id:o",
                "u.email:u",
                "u.id:u",
                "u.name:u"
            ]
        );
        assert!(pg("SELECT /* c */ | FROM users WHERE 'x").is_empty());
    }
}
