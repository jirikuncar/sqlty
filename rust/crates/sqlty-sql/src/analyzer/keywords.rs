//! The keywords and clause snippets that fit a cursor, for completion.
//!
//! [`keywords`] reads the tokens before the cursor: at the start of a statement it offers
//! the statements, after `SELECT` its quantifiers, after a set operator the next `SELECT`,
//! and after a finished item of a clause the clauses that may follow it in the dialect. A
//! snippet uses the LSP syntax: `${1:name}` is a tab stop with a placeholder.

use super::complete::Tok;
use super::SqlDialect;

/// A keyword, or a clause skeleton with its snippet.
pub(super) type Keyword = (&'static str, Option<&'static str>);

const SELECT: Keyword = ("SELECT … FROM …", Some("SELECT ${1} FROM ${2}"));
const STATEMENTS: [Keyword; 5] = [
    SELECT,
    ("WITH … AS (…)", Some("WITH ${1:name} AS (\n    ${2}\n)")),
    (
        "INSERT INTO … VALUES (…)",
        Some("INSERT INTO ${1:table} (${2}) VALUES (${3})"),
    ),
    ("UPDATE … SET …", Some("UPDATE ${1:table} SET ${2}")),
    (
        "DELETE FROM … WHERE …",
        Some("DELETE FROM ${1:table} WHERE ${2}"),
    ),
];
const SET_OPERATORS: [&str; 3] = ["UNION", "INTERSECT", "EXCEPT"];
/// Words that start or join a clause: what follows them is no finished item.
const CLAUSE_WORDS: [&str; 46] = [
    "SELECT",
    "DISTINCT",
    "ALL",
    "FROM",
    "JOIN",
    "INNER",
    "LEFT",
    "RIGHT",
    "FULL",
    "CROSS",
    "NATURAL",
    "OUTER",
    "LATERAL",
    "ON",
    "USING",
    "WHERE",
    "GROUP",
    "BY",
    "HAVING",
    "ORDER",
    "LIMIT",
    "OFFSET",
    "QUALIFY",
    "WINDOW",
    "UNION",
    "INTERSECT",
    "EXCEPT",
    "WITH",
    "AS",
    "INSERT",
    "INTO",
    "VALUES",
    "UPDATE",
    "SET",
    "DELETE",
    "RETURNING",
    "AND",
    "OR",
    "NOT",
    "IN",
    "IS",
    "LIKE",
    "ILIKE",
    "BETWEEN",
    "CASE",
    "WHEN",
];

/// What fits after the `tokens` before the cursor (without the word typed there), in the
/// order they are offered.
pub(super) fn keywords(tokens: &[Tok], dialect: SqlDialect) -> Vec<Keyword> {
    let is = |tok: Option<&Tok>, words: &[&str]| {
        tok.is_some_and(|t| t.word && words.iter().any(|w| t.text.eq_ignore_ascii_case(w)))
    };
    let prev = tokens.last();
    let before = tokens.len().checked_sub(2).map(|i| &tokens[i]);
    let distinct_on = matches!(dialect, SqlDialect::Postgres | SqlDialect::Other("duckdb"));
    match prev {
        None => STATEMENTS.to_vec(),
        Some(tok) if tok.text == ";" => STATEMENTS.to_vec(),
        Some(tok) if tok.text == "(" && is(before, &["AS", "IN", "EXISTS", "FROM", "JOIN"]) => {
            vec![SELECT]
        }
        Some(_) if is(prev, &["SELECT"]) => {
            let mut found = vec![("DISTINCT", None)];
            if distinct_on {
                found.push(("DISTINCT ON (…)", Some("DISTINCT ON (${1})")));
            }
            found
        }
        Some(_) if is(prev, &SET_OPERATORS) => vec![("ALL", None), ("DISTINCT", None), SELECT],
        Some(_) if is(prev, &["ALL", "DISTINCT"]) && is(before, &SET_OPERATORS) => vec![SELECT],
        Some(tok) if finishes(tok) => following(tokens, dialect),
        Some(_) => Vec::new(),
    }
}

/// Whether `tok` ends an item: a name, a number, a string, `*` or `)`.
fn finishes(tok: &Tok) -> bool {
    tok.text == ")"
        || tok.text.starts_with('\'')
        || tok.text == "*"
        || (tok.word
            && !CLAUSE_WORDS
                .iter()
                .any(|w| tok.text.eq_ignore_ascii_case(w)))
}

/// The clauses that may follow the clause the end of `tokens` is in.
fn following(tokens: &[Tok], dialect: SqlDialect) -> Vec<Keyword> {
    let Some((clause, at)) = clause(tokens) else {
        return Vec::new();
    };
    let statement = statement(tokens, at);
    let dml = matches!(statement, "UPDATE" | "DELETE" | "INSERT");
    let returning = dialect != SqlDialect::MySql;
    let duckdb = dialect == SqlDialect::Other("duckdb");
    let mut found: Vec<Keyword> = Vec::new();
    let mut push = |words: &[&'static str]| found.extend(words.iter().map(|w| (*w, None)));
    let tail = |found: &mut Vec<Keyword>, from: usize| {
        const TAIL: [&str; 7] = [
            "GROUP BY", "HAVING", "QUALIFY", "ORDER BY", "LIMIT", "UNION", "EXCEPT",
        ];
        found.extend(
            TAIL[from..]
                .iter()
                .filter(|w| duckdb || **w != "QUALIFY")
                .map(|w| (*w, None)),
        );
        found.push(("INTERSECT", None));
    };
    match clause {
        "SELECT" => push(&["FROM"]),
        "FROM" | "JOIN" | "ON" | "USING" if statement == "DELETE" => {
            push(&["WHERE"]);
            if returning {
                push(&["RETURNING"]);
            }
        }
        "FROM" | "JOIN" | "ON" | "USING" => {
            if clause == "JOIN" {
                push(&["ON", "USING"]);
            }
            push(&["WHERE", "JOIN", "LEFT JOIN", "INNER JOIN", "CROSS JOIN"]);
            tail(&mut found, 0);
        }
        "WHERE" if dml => {
            if returning {
                push(&["RETURNING"]);
            }
        }
        "WHERE" => tail(&mut found, 0),
        "GROUP BY" => tail(&mut found, 1),
        "HAVING" => tail(&mut found, 2),
        "QUALIFY" => tail(&mut found, 3),
        "ORDER BY" => {
            push(&["ASC", "DESC", "LIMIT"]);
        }
        "LIMIT" => push(&["OFFSET"]),
        "UPDATE" => push(&["SET"]),
        "SET" => {
            push(&["WHERE"]);
            if returning {
                push(&["RETURNING"]);
            }
            if dialect != SqlDialect::MySql {
                push(&["FROM"]);
            }
        }
        "INTO" => {
            found.push(("VALUES (…)", Some("VALUES (${1})")));
            found.push(SELECT);
        }
        "VALUES" => {
            if returning {
                push(&["RETURNING"]);
            }
            if dialect == SqlDialect::MySql {
                push(&["ON DUPLICATE KEY UPDATE"]);
            } else {
                push(&["ON CONFLICT"]);
            }
        }
        "WITH" => {
            found.extend(STATEMENTS[..1].iter().chain(&STATEMENTS[2..]).copied());
        }
        _ => {}
    }
    found
}

/// The clause the end of `tokens` is in, at its depth (`GROUP BY` and `ORDER BY` as one),
/// and its position.
fn clause(tokens: &[Tok]) -> Option<(&'static str, usize)> {
    const CLAUSES: [&str; 17] = [
        "SELECT",
        "FROM",
        "JOIN",
        "ON",
        "USING",
        "WHERE",
        "HAVING",
        "QUALIFY",
        "LIMIT",
        "OFFSET",
        "SET",
        "VALUES",
        "RETURNING",
        "UPDATE",
        "INTO",
        "WITH",
        "BY",
    ];
    let depth = tokens.last()?.depth;
    for (i, tok) in tokens.iter().enumerate().rev() {
        if tok.depth < depth {
            return None;
        }
        if tok.depth > depth || !tok.word {
            continue;
        }
        let Some(&clause) = CLAUSES.iter().find(|w| tok.text.eq_ignore_ascii_case(w)) else {
            continue;
        };
        if clause != "BY" {
            return Some((clause, i));
        }
        let by = i
            .checked_sub(1)
            .map(|j| tokens[j].text.to_ascii_uppercase());
        return match by.as_deref() {
            Some("GROUP") => Some(("GROUP BY", i)),
            Some("ORDER") => Some(("ORDER BY", i)),
            _ => None,
        };
    }
    None
}

/// The statement verb of the statement that holds position `at` of `tokens`: its first
/// `SELECT`, `INSERT`, `UPDATE` or `DELETE` at depth 0.
fn statement(tokens: &[Tok], at: usize) -> &'static str {
    let start = tokens[..at]
        .iter()
        .rposition(|t| t.text == ";")
        .map_or(0, |i| i + 1);
    tokens[start..]
        .iter()
        .filter(|t| t.depth == 0 && t.word)
        .find_map(|t| {
            ["SELECT", "INSERT", "UPDATE", "DELETE"]
                .into_iter()
                .find(|w| t.text.eq_ignore_ascii_case(w))
        })
        .unwrap_or("")
}
