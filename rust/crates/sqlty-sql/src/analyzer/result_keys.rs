//! What an `ORDER BY` or `GROUP BY` key may name besides a column of the relations in
//! scope: a select item, by its alias or its position (`1`, `2` ...).
//!
//! In a set operation, `ORDER BY` names the result columns of its first branch, and the
//! columns of the branches' tables are not in scope.

use std::ops::Range;

use super::complete::{Candidate, Tok};
use super::hover::AFTER_SELECT;
use super::keywords::clause;
use super::nullability::Nullability;
use super::{analyze_select, Column, SchemaData};

/// The select list of a `SELECT`: the tokens of each item, and the first `*` or `alias.*`.
pub(super) struct SelectList {
    pub(super) depth: usize,
    pub(super) items: Vec<Range<usize>>,
    pub(super) star: Option<usize>,
}

/// The select list of the `SELECT` at token `select`, up to the clause that ends it.
pub(super) fn select_list(tokens: &[Tok], select: usize) -> SelectList {
    let depth = tokens[select].depth;
    let is = |at: usize, words: &[&str]| {
        tokens
            .get(at)
            .is_some_and(|tok| tok.word && words.iter().any(|w| tok.text.eq_ignore_ascii_case(w)))
    };
    let mut i = select + 1;
    if is(i, &["DISTINCT", "ALL"]) {
        i += 1;
        if is(i, &["ON"]) {
            i += 1;
            while tokens
                .get(i)
                .is_some_and(|tok| tok.depth > depth || tok.text == "(")
            {
                i += 1;
            }
            i += 1;
        }
    }
    let (mut items, mut star, mut start) = (Vec::new(), None, i);
    let mut end = tokens.len();
    for (n, tok) in tokens.iter().enumerate().skip(i) {
        if tok.depth < depth || (tok.depth == depth && (tok.text == ";" || is(n, &AFTER_SELECT))) {
            end = n;
            break;
        }
        if tok.depth == depth && tok.text == "," {
            items.push(start..n);
            start = n + 1;
            continue;
        }
        let after_dot = n > 0 && tokens[n - 1].text == ".";
        if tok.depth == depth && tok.text == "*" && (n == start || after_dot) && star.is_none() {
            star = Some(items.len());
        }
    }
    items.push(start..end.max(start));
    SelectList { depth, items, star }
}

/// The aliases and positions of the select list an `ORDER BY` or `GROUP BY` key at the end
/// of `tokens` may name, that match `typed`, with whether the columns of the relations in
/// scope are out of it (`ORDER BY` of a set operation).
pub(super) fn result_keys(
    query: &str,
    tokens: &[Tok],
    dialect: &str,
    schema: &SchemaData,
    typed: impl Fn(&str) -> bool,
) -> Option<(Vec<Candidate>, bool)> {
    let keyed = Keyed::at_end(tokens)?;
    let list = select_list(tokens, keyed.select);
    let columns = keyed.columns(query, tokens, dialect, schema);
    let only_results = keyed.set_operation && keyed.order;
    let aliases: Vec<Option<&str>> = list.items.iter().map(|item| alias(tokens, item)).collect();
    let shown = |item: &Range<usize>| {
        let (first, last) = (
            tokens.get(item.start)?,
            tokens.get(item.end.checked_sub(1)?)?,
        );
        Some(query[first.span.start..last.span.end].to_string())
    };
    let results: Vec<Output> = match list.star {
        Some(_) => columns
            .iter()
            .flatten()
            .map(|column| {
                let aliased = aliases
                    .iter()
                    .flatten()
                    .any(|a| a.eq_ignore_ascii_case(&column.name));
                let name = (only_results || aliased).then(|| column.name.clone());
                Output {
                    shown: Some(column.name.clone()),
                    column: Some(column),
                    name,
                }
            })
            .collect(),
        None => {
            let per_item = columns.as_ref().filter(|c| c.len() == list.items.len());
            list.items
                .iter()
                .enumerate()
                .map(|(at, item)| {
                    let column = per_item.map(|columns| &columns[at]);
                    let name = aliases[at]
                        .map(str::to_string)
                        .or_else(|| column.filter(|_| only_results).map(|c| c.name.clone()));
                    Output {
                        shown: shown(item),
                        column,
                        name,
                    }
                })
                .collect()
        }
    };
    let candidate = |label: String, output: &Output| {
        Candidate::column(
            &label,
            output.shown.as_deref().unwrap_or_default(),
            output.column.and_then(|c| c.sql_type.as_deref()),
            output
                .column
                .map_or(Nullability::Unknown, |c| c.nullability),
        )
    };
    let named = results
        .iter()
        .filter_map(|result| Some(candidate(result.name.clone()?, result)));
    let positions = results
        .iter()
        .enumerate()
        .map(|(at, result)| candidate((at + 1).to_string(), result));
    let found = named
        .chain(positions)
        .filter(|candidate| typed(&candidate.label))
        .collect();
    Some((found, only_results))
}

/// A result column a key may name: its item, or under a `*` its name, with the name a key
/// may say.
struct Output<'c> {
    shown: Option<String>,
    column: Option<&'c Column>,
    name: Option<String>,
}

/// The `SELECT` token and the position of the select item a whole `ORDER BY` or
/// `GROUP BY` key at token `at` names, by alias or position.
pub(super) fn named_item(tokens: &[Tok], at: usize) -> Option<(usize, usize)> {
    let key = &tokens[at];
    let starts = at
        .checked_sub(1)
        .is_some_and(|i| tokens[i].text == "," || tokens[i].text.eq_ignore_ascii_case("BY"));
    let ends = tokens
        .get(at + 1)
        .is_none_or(|next| next.depth < key.depth || !matches!(next.text.as_str(), "." | "("));
    if !(key.word && starts && ends) {
        return None;
    }
    let keyed = Keyed::at_end(&tokens[..at])?;
    let list = select_list(tokens, keyed.select);
    let index = match key.text.parse::<usize>() {
        Ok(position) => position.checked_sub(1).filter(|&i| i < list.items.len())?,
        Err(_) => list.items.iter().position(|item| {
            alias(tokens, item).is_some_and(|alias| alias.eq_ignore_ascii_case(&key.text))
        })?,
    };
    Some((keyed.select, index))
}

/// The alias an item names itself with `AS`.
fn alias<'t>(tokens: &'t [Tok], item: &Range<usize>) -> Option<&'t str> {
    let [.., as_, name] = tokens.get(item.clone())? else {
        return None;
    };
    (as_.text.eq_ignore_ascii_case("AS") && name.word).then_some(name.text.as_str())
}

/// The `ORDER BY` or `GROUP BY` clause the end of some tokens is in.
struct Keyed {
    /// Whether it is `ORDER BY`.
    order: bool,
    /// The token of its `ORDER` or `GROUP`.
    keyword: usize,
    /// The token that starts its statement or subquery.
    start: usize,
    /// The `SELECT` whose list it names: the first of a set operation for `ORDER BY`, the
    /// last before it for `GROUP BY`.
    select: usize,
    set_operation: bool,
}

impl Keyed {
    fn at_end(tokens: &[Tok]) -> Option<Keyed> {
        let (name, by) = clause(tokens)?;
        let order = match name {
            "ORDER BY" => true,
            "GROUP BY" => false,
            _ => return None,
        };
        let keyword = by - 1;
        let depth = tokens[keyword].depth;
        let start = tokens[..keyword]
            .iter()
            .rposition(|t| t.depth < depth || (t.text == ";" && t.depth == depth))
            .map_or(0, |i| i + 1);
        let at_depth = |words: &'static [&'static str]| {
            (start..keyword).filter(move |&i| {
                let t = &tokens[i];
                t.depth == depth && t.word && words.iter().any(|w| t.text.eq_ignore_ascii_case(w))
            })
        };
        let mut selects = at_depth(&["SELECT"]);
        let first = selects.next()?;
        let select = if order {
            first
        } else {
            selects.next_back().unwrap_or(first)
        };
        let set_operation = at_depth(&["UNION", "INTERSECT", "EXCEPT"]).next().is_some();
        Some(Keyed {
            order,
            keyword,
            start,
            select,
            set_operation,
        })
    }

    /// The result columns of the statement up to the clause, when it names the list of its
    /// first `SELECT`.
    fn columns(
        &self,
        query: &str,
        tokens: &[Tok],
        dialect: &str,
        schema: &SchemaData,
    ) -> Option<Vec<Column>> {
        let depth = tokens[self.select].depth;
        let first = tokens[self.start..self.keyword]
            .iter()
            .position(|t| t.depth == depth && t.text.eq_ignore_ascii_case("SELECT"))?;
        if self.start + first != self.select {
            return None;
        }
        let text = &query[tokens[self.start].span.start..tokens[self.keyword].span.start];
        analyze_select(text, dialect, Some(schema))
    }
}
