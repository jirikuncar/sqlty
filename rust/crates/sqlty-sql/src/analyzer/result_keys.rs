//! What an `ORDER BY` or `GROUP BY` key may name besides a column of the relations in
//! scope: a select item, by its alias or its position (`1`, `2` ...).
//!
//! In a set operation, `ORDER BY` names the result columns of its first branch, and the
//! columns of the branches' tables are not in scope. A name or position is a key only as a
//! whole key, never inside an expression.

use std::ops::Range;

use super::complete::{ends_item, is_keyword, Candidate, CandidateKind, Tok};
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

/// The result columns an `ORDER BY` or `GROUP BY` key that starts at the end of `tokens`
/// may name, in order: under a `*`, the columns it expands to.
pub(super) struct Keys<'q> {
    pub(super) results: Vec<Output>,
    /// The statement before the clause, which types the results.
    pub(super) analyzed: &'q str,
    /// Whether the key is in `ORDER BY`, where an alias wins over a column in scope.
    pub(super) order: bool,
    /// Whether the columns of the relations in scope are out of it: `ORDER BY` of a set
    /// operation.
    pub(super) only_results: bool,
}

/// A result column: its select item (or name, under a `*`), its type when known, and the
/// name a key may say.
pub(super) struct Output {
    pub(super) shown: Option<String>,
    pub(super) column: Option<Column>,
    pub(super) name: Option<String>,
}

impl Keys<'_> {
    /// The position of the result `key` names: a position, or a name.
    pub(super) fn named(&self, key: &str) -> Option<usize> {
        match key.parse::<usize>() {
            Ok(position) => position.checked_sub(1).filter(|&i| i < self.results.len()),
            Err(_) => self.results.iter().position(|result| {
                result
                    .name
                    .as_deref()
                    .is_some_and(|name| name.eq_ignore_ascii_case(key))
            }),
        }
    }

    /// The names and positions that match `typed`.
    pub(super) fn candidates(&self, typed: impl Fn(&str) -> bool) -> Vec<Candidate> {
        let candidate = |label: String, output: &Output| Candidate {
            label,
            kind: CandidateKind::Result,
            detail: output.shown.clone(),
            sql_type: output.column.as_ref().and_then(|c| c.sql_type.clone()),
            nullable: output.column.as_ref().and_then(|c| match c.nullability {
                Nullability::Nullable => Some(true),
                Nullability::NonNull => Some(false),
                Nullability::Unknown => None,
            }),
            description: None,
        };
        let named = self
            .results
            .iter()
            .filter_map(|result| Some(candidate(result.name.clone()?, result)));
        let positions = self
            .results
            .iter()
            .enumerate()
            .map(|(at, result)| candidate((at + 1).to_string(), result));
        named
            .chain(positions)
            .filter(|candidate| typed(&candidate.label))
            .collect()
    }
}

/// What a whole key that starts at the end of `tokens` may name; `None` outside the start
/// of an `ORDER BY` or `GROUP BY` key.
pub(super) fn result_keys<'q>(
    query: &'q str,
    tokens: &[Tok],
    dialect: &str,
    schema: &SchemaData,
) -> Option<Keys<'q>> {
    let keyed = Keyed::at_end(tokens)?;
    let starts = tokens.last().is_some_and(|tok| {
        tok.depth == tokens[keyed.keyword].depth
            && (tok.text == "," || tok.text.eq_ignore_ascii_case("BY"))
    });
    if !starts {
        return None;
    }
    let list = select_list(tokens, keyed.select);
    let analyzed = &query[tokens[keyed.start].span.start..tokens[keyed.keyword].span.start];
    let columns = keyed
        .names_first_list(tokens)
        .then(|| analyze_select(analyzed, dialect, Some(schema)))
        .flatten();
    let only_results = keyed.set_operation && keyed.order;
    let aliases: Vec<Option<&str>> = list.items.iter().map(|item| alias(tokens, item)).collect();
    let shown = |item: &Range<usize>| {
        let (first, last) = (
            tokens.get(item.start)?,
            tokens.get(item.end.checked_sub(1)?)?,
        );
        Some(query[first.span.start..last.span.end].to_string())
    };
    let mut seen = rustc_hash::FxHashSet::default();
    let mut unique = |name: Option<String>| name.filter(|name| seen.insert(name.to_lowercase()));
    let results: Vec<Output> = match (list.star, columns) {
        (Some(_), columns) => columns
            .into_iter()
            .flatten()
            .map(|column| {
                let aliased = aliases
                    .iter()
                    .flatten()
                    .any(|a| a.eq_ignore_ascii_case(&column.name));
                Output {
                    shown: Some(column.name.clone()),
                    name: unique((only_results || aliased).then(|| column.name.clone())),
                    column: Some(column),
                }
            })
            .collect(),
        (None, columns) => {
            let mut per_item = columns
                .filter(|c| c.len() == list.items.len())
                .map(Vec::into_iter);
            list.items
                .iter()
                .zip(aliases)
                .map(|(item, alias)| {
                    let column = per_item.as_mut().and_then(Iterator::next);
                    let name = alias.map(str::to_string).or_else(|| {
                        column
                            .as_ref()
                            .filter(|_| only_results)
                            .map(|c| c.name.clone())
                    });
                    Output {
                        shown: shown(item),
                        name: unique(name),
                        column,
                    }
                })
                .collect()
        }
    };
    Some(Keys {
        results,
        analyzed,
        order: keyed.order,
        only_results,
    })
}

/// The alias an item names itself with: after `AS`, or a name right after the expression.
fn alias<'t>(tokens: &'t [Tok], item: &Range<usize>) -> Option<&'t str> {
    let [.., before, name] = tokens.get(item.clone())? else {
        return None;
    };
    let one_of = |tok: &Tok, words: &[&str]| words.iter().any(|w| tok.text.eq_ignore_ascii_case(w));
    let named = name.word
        && !name.text.starts_with(|c: char| c.is_ascii_digit())
        && !is_keyword(&name.text)
        && !one_of(name, &["NULL", "TRUE", "FALSE", "END", "ASC", "DESC"]);
    let implicit = before.depth == name.depth
        && ends_item(before)
        && !one_of(before, &["IS", "NOT", "DISTINCT", "ALL", "INTERVAL"]);
    (named && (one_of(before, &["AS"]) || implicit)).then_some(name.text.as_str())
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
        // `* EXCEPT (col)` in BigQuery and Databricks leaves out columns.
        let set_operation =
            at_depth(&["UNION", "INTERSECT", "EXCEPT"]).any(|i| tokens[i - 1].text != "*");
        Some(Keyed {
            order,
            keyword,
            start,
            select,
            set_operation,
        })
    }

    /// Whether the list it names is its statement's first, which types its results.
    fn names_first_list(&self, tokens: &[Tok]) -> bool {
        let depth = tokens[self.select].depth;
        tokens[self.start..self.keyword]
            .iter()
            .position(|t| t.depth == depth && t.text.eq_ignore_ascii_case("SELECT"))
            .is_some_and(|first| self.start + first == self.select)
    }
}
