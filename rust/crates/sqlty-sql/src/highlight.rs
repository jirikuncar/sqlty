//! What to color in a query: keywords, function names, literals, comments, operators,
//! placeholders, cast types, and names by what they resolve to.
//!
//! sqlparser knows 900 keywords, `name`, `status` and `type` among them, so a word is a
//! keyword only when it is in [`KEYWORDS`]: the words PostgreSQL reserves
//! (<https://www.postgresql.org/docs/17/sql-keywords-appendix.html>) and the verbs and
//! clauses of a statement, which a query rarely uses as a name. A quoted word, or one after
//! a `.`, is a name. Any other word directly followed by `(` is a function, unless it names
//! a table, a CTE, an alias or a type: after a name, `)`, `::` or one of
//! [`RELATION_WORDS`], or before `) AS (`. The word after `::`, or after the `AS` of
//! `CAST(`, is a type.
//!
//! The other names take what the analyzer resolves them to, as `sqlty check` reads the
//! query: a table, view, schema, alias, CTE or column. A name that resolves to nothing, or
//! any name of a query that does not parse, stays uncolored.
//!
//! ```
//! use sqlty_sql::highlight::{highlight, Highlight};
//!
//! let sql = "SELECT name FROM users WHERE id = $1 -- one";
//! let found: Vec<_> = highlight(sql, "postgres", None)
//!     .into_iter()
//!     .map(|(range, kind)| (&sql[range], kind))
//!     .collect();
//! assert_eq!(
//!     found,
//!     [
//!         ("SELECT", Highlight::Keyword),
//!         ("FROM", Highlight::Keyword),
//!         ("WHERE", Highlight::Keyword),
//!         ("=", Highlight::Operator),
//!         ("$1", Highlight::Parameter),
//!         ("-- one", Highlight::Comment),
//!     ]
//! );
//! ```

use std::ops::Range;

use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Token, TokenWithSpan, Tokenizer, Whitespace};

use crate::analyzer::{SchemaData, SqlDialect};
use crate::placeholders::percent_placeholders;

/// How to color a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Highlight {
    /// `SELECT`, `FROM`, `NULL`, ...
    Keyword,
    /// `count` in `count(*)`, `now` in `pg_catalog.now()`.
    Function {
        /// A schema is loaded and does not define it.
        builtin: bool,
    },
    /// A quoted string.
    String,
    /// A number.
    Number,
    /// `-- ...` or `/* ... */`.
    Comment,
    /// `=`, `::`, `->>`, `*`, ...
    Operator,
    /// `$1`, `?`, `:name`, `%s`, `%(name)s`.
    Parameter,
    /// A schema table.
    Table,
    /// A schema view.
    View,
    /// The schema that qualifies a table: `public` in `public.users`.
    Schema,
    /// An alias or a CTE.
    Variable {
        /// Where the query defines it.
        declaration: bool,
    },
    /// A column.
    Column {
        /// The project deprecates it.
        deprecated: bool,
    },
    /// A cast's type: `int` in `x::int` or `CAST(x AS int)`, each word of
    /// `double precision`.
    Type {
        /// A schema is loaded and does not define it.
        builtin: bool,
    },
    /// A string a column of known values is compared with or set to, and holds: `'paid'`
    /// in `status = 'paid'`, for an enum or a `CHECK (status IN (...))`.
    EnumMember,
}

impl Highlight {
    /// The LSP semantic token type: `keyword`, `function`, `class` for a table, `interface`
    /// for a view, `namespace` for a schema, `variable` for an alias or CTE, `property` for
    /// a column, `type`, ...
    pub fn token_type(self) -> &'static str {
        match self {
            Highlight::Keyword => "keyword",
            Highlight::Function { .. } => "function",
            Highlight::String => "string",
            Highlight::Number => "number",
            Highlight::Comment => "comment",
            Highlight::Operator => "operator",
            Highlight::Parameter => "parameter",
            Highlight::Table => "class",
            Highlight::View => "interface",
            Highlight::Schema => "namespace",
            Highlight::Variable { .. } => "variable",
            Highlight::Column { .. } => "property",
            Highlight::Type { .. } => "type",
            Highlight::EnumMember => "enumMember",
        }
    }

    /// The LSP semantic token modifiers: `declaration`, `defaultLibrary` or `deprecated`.
    pub fn modifiers(self) -> &'static [&'static str] {
        match self {
            Highlight::Function { builtin: true } | Highlight::Type { builtin: true } => {
                &["defaultLibrary"]
            }
            Highlight::Variable { declaration: true } => &["declaration"],
            Highlight::Column { deprecated: true } => &["deprecated"],
            _ => &[],
        }
    }
}

/// The tokens of `sql` to color, in order, as byte ranges. A query that stops in the
/// middle of a token, as it does while typed, is colored up to that token.
///
/// Names are colored by what they resolve to in the query and `schema`, as `sqlty check`
/// reads them: one parse and one analysis of each statement. A query that does not
/// parse keeps the colors its tokens give: keywords, functions and cast types.
pub fn highlight(
    sql: &str,
    dialect: &str,
    schema: Option<&SchemaData>,
) -> Vec<(Range<usize>, Highlight)> {
    let (dialect, schema) = crate::analyzer::route(sql, dialect, schema);
    let names = crate::analyzer::parse(sql, dialect).names(schema);
    let schema = schema.unwrap_or_else(|| crate::catalog::empty(SqlDialect::from_name(dialect)));
    // Without a schema, a function or type the database defines looks built in.
    let builtin = |name: String, defines: fn(&SchemaData, &str) -> bool| {
        !schema.is_empty() && !defines(schema, &name)
    };
    let dialect = SqlDialect::from_name(dialect).parser_dialect();
    let tokens = match Tokenizer::new(dialect.as_ref(), sql).tokenize_with_location() {
        Ok(tokens) => tokens,
        Err(error) => {
            let end = Offsets::new(sql).offset(error.location).unwrap_or(0);
            Tokenizer::new(dialect.as_ref(), &sql[..end])
                .tokenize_with_location()
                .unwrap_or_default()
        }
    };
    let mut offsets = Offsets::new(sql);
    let percent = percent_placeholders(sql);
    let mut found: Vec<_> = percent
        .iter()
        .map(|at| (at.clone(), Highlight::Parameter))
        .collect();
    let calls = calls(&tokens);
    let types = cast_types(&tokens);
    let mut names = names.into_iter().peekable();
    let mut after_period = false;
    for (at, TokenWithSpan { token, span }) in tokens.iter().enumerate() {
        let kind = match token {
            Token::Whitespace(
                Whitespace::SingleLineComment { .. } | Whitespace::MultiLineComment(_),
            ) => Some(Highlight::Comment),
            Token::Whitespace(_) => continue,
            Token::Word(word) => {
                let typed = types
                    .binary_search_by_key(&at, |(at, _)| *at)
                    .ok()
                    .map(|found| types[found].1);
                let cast_type = |first: usize| Highlight::Type {
                    builtin: builtin(qualified(&tokens, first, schema), SchemaData::defines_type),
                };
                // `with` of `timestamp with time zone` is a type; `FROM` of `x:: FROM` is not.
                if let Some(first) = typed.filter(|&first| first != at) {
                    Some(cast_type(first))
                } else if word.quote_style.is_none()
                    && !after_period
                    && KEYWORDS
                        .binary_search(&word.value.to_ascii_uppercase().as_str())
                        .is_ok()
                    && !(CALLED_KEYWORDS
                        .iter()
                        .any(|k| word.value.eq_ignore_ascii_case(k))
                        && calls.binary_search(&at).is_ok())
                {
                    Some(Highlight::Keyword)
                } else if calls.binary_search(&at).is_ok() {
                    Some(Highlight::Function {
                        builtin: builtin(
                            qualified(&tokens, at, schema),
                            SchemaData::defines_function,
                        ),
                    })
                } else {
                    typed.map(cast_type)
                }
            }
            Token::Number(..) => Some(Highlight::Number),
            Token::Placeholder(_) | Token::Question => Some(Highlight::Parameter),
            Token::Comma
            | Token::LParen
            | Token::RParen
            | Token::LBracket
            | Token::RBracket
            | Token::LBrace
            | Token::RBrace
            | Token::Period
            | Token::SemiColon
            | Token::EOF => None,
            Token::Char(_) | Token::CustomBinaryOperator(_) => Some(Highlight::Operator),
            other if is_string(other) => Some(Highlight::String),
            _ => Some(Highlight::Operator),
        };
        after_period = *token == Token::Period;
        let (Some(start), Some(end)) = (offsets.offset(span.start), offsets.offset(span.end))
        else {
            continue;
        };
        let end = start + sql[start..end].trim_end().len();
        while names.next_if(|(range, _)| range.start < start).is_some() {}
        let name = names
            .next_if(|(range, _)| *range == (start..end))
            .map(|(_, name)| name);
        let kind = match (kind, name) {
            (None | Some(Highlight::Type { .. } | Highlight::String), Some(name)) => name,
            (Some(kind), _) => kind,
            (None, None) => continue,
        };
        let after = percent.partition_point(|at| at.end <= start);
        if start < end && !percent.get(after).is_some_and(|at| at.contains(&start)) {
            found.push((start..end, kind));
        }
    }
    found.sort_by_key(|(range, _)| range.start);
    found
}

/// The name of the word `tokens[at]` with its qualifiers, folded as the schema keys it.
fn qualified(tokens: &[TokenWithSpan], at: usize, schema: &SchemaData) -> String {
    let mut parts = Vec::new();
    let mut i = at;
    loop {
        if let Token::Word(word) = &tokens[i].token {
            parts.push(schema.fold_typed(&word.to_string()));
        }
        match i.checked_sub(2) {
            Some(before) if tokens[i - 1].token == Token::Period => i = before,
            _ => break,
        }
    }
    parts.reverse();
    parts.join(".")
}

/// The indexes of the words that name a cast's type, in order, each with the index of the
/// type's first word: the type after `::`, and after the `AS` of `CAST(`, `TRY_CAST(` or
/// `SAFE_CAST(`. A qualified type colors its last part, a type of many words each.
fn cast_types(tokens: &[TokenWithSpan]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut casts = Vec::new();
    let (mut cast, mut typed) = (false, false);
    for (at, TokenWithSpan { token, .. }) in tokens.iter().enumerate() {
        match token {
            Token::Whitespace(_) => continue,
            Token::Word(word) if typed => {
                if tokens
                    .get(at + 1)
                    .is_none_or(|next| next.token != Token::Period)
                {
                    found.push((at, at));
                    found.extend(type_words(tokens, at, &word.value).map(|word| (word, at)));
                    typed = false;
                }
                continue;
            }
            Token::Period if typed => continue,
            Token::DoubleColon => typed = true,
            Token::LParen => casts.push(cast),
            Token::RParen => {
                casts.pop();
            }
            Token::Word(word) if word.quote_style.is_none() => {
                let is = |name: &str| word.value.eq_ignore_ascii_case(name);
                typed = is("AS") && casts.last() == Some(&true);
                cast = ["CAST", "TRY_CAST", "SAFE_CAST"].into_iter().any(is);
                continue;
            }
            _ => typed = false,
        }
        cast = false;
    }
    found
}

/// The type names of more than one word: PostgreSQL's
/// (<https://www.postgresql.org/docs/17/datatype.html#DATATYPE-TABLE>) and the `SIGNED` and
/// `UNSIGNED` of MySQL's `CAST` (<https://dev.mysql.com/doc/refman/8.4/en/cast-functions.html>).
const TYPE_WORDS: &[&[&str]] = &[
    &["bit", "varying"],
    &["char", "varying"],
    &["character", "varying"],
    &["double", "precision"],
    &["interval", "day", "to", "hour"],
    &["interval", "day", "to", "minute"],
    &["interval", "day", "to", "second"],
    &["interval", "day"],
    &["interval", "hour", "to", "minute"],
    &["interval", "hour", "to", "second"],
    &["interval", "hour"],
    &["interval", "minute", "to", "second"],
    &["interval", "minute"],
    &["interval", "month"],
    &["interval", "second"],
    &["interval", "year", "to", "month"],
    &["interval", "year"],
    &["national", "char", "varying"],
    &["national", "character", "varying"],
    &["national", "character"],
    &["signed", "integer"],
    &["time", "with", "time", "zone"],
    &["time", "without", "time", "zone"],
    &["timestamp", "with", "time", "zone"],
    &["timestamp", "without", "time", "zone"],
    &["unsigned", "integer"],
];

/// The indexes of the words after `tokens[first]`, `spelled`, that continue its type's name, as
/// `precision` does `double`, past a precision after the first word: `timestamp(3) with
/// time zone`.
fn type_words<'t>(
    tokens: &'t [TokenWithSpan],
    first: usize,
    spelled: &str,
) -> impl Iterator<Item = usize> + 't {
    let mut next = (first + 1..tokens.len())
        .filter(|&at| !matches!(tokens[at].token, Token::Whitespace(_)))
        .peekable();
    if next
        .peek()
        .is_some_and(|&at| tokens[at].token == Token::LParen)
    {
        next.find(|&at| tokens[at].token == Token::RParen);
    }
    let words: Vec<(usize, &str)> = next
        .take(3)
        .map_while(|at| match &tokens[at].token {
            Token::Word(word) if word.quote_style.is_none() => Some((at, word.value.as_str())),
            _ => None,
        })
        .collect();
    let longest = TYPE_WORDS
        .iter()
        .filter(|name| {
            name[0].eq_ignore_ascii_case(spelled)
                && name.len() <= words.len() + 1
                && name[1..]
                    .iter()
                    .zip(&words)
                    .all(|(part, (_, word))| part.eq_ignore_ascii_case(word))
        })
        .map(|name| name.len() - 1)
        .max()
        .unwrap_or(0);
    words.into_iter().take(longest).map(|(at, _)| at)
}

/// The indexes of the words called as functions, in order: each directly followed by `(`, and
/// not a table, CTE, alias or type. One pass, and one more to pair parentheses.
fn calls(tokens: &[TokenWithSpan]) -> Vec<usize> {
    let significant: Vec<usize> = (0..tokens.len())
        .filter(|&at| !matches!(tokens[at].token, Token::Whitespace(_)))
        .collect();
    let mut closing = vec![None; significant.len()];
    let mut open = Vec::new();
    for (k, &at) in significant.iter().enumerate() {
        match tokens[at].token {
            Token::LParen => open.push(k),
            Token::RParen => {
                if let Some(opened) = open.pop() {
                    closing[opened] = Some(k);
                }
            }
            _ => {}
        }
    }
    let token = |k: usize| significant.get(k).map(|&at| &tokens[at].token);
    let word = |k: usize, words: &[&str]| {
        matches!(token(k), Some(Token::Word(w)) if w.quote_style.is_none()
            && words.iter().any(|word| w.value.eq_ignore_ascii_case(word)))
    };
    let mut found = Vec::new();
    for (k, &at) in significant.iter().enumerate() {
        if !matches!(tokens[at].token, Token::Word(_))
            || tokens
                .get(at + 1)
                .is_none_or(|next| next.token != Token::LParen)
        {
            continue;
        }
        let mut first = k;
        while first >= 2 && token(first - 1) == Some(&Token::Period) {
            first -= 2;
        }
        let names = first.checked_sub(1).is_some_and(|before| {
            word(before, RELATION_WORDS)
                || matches!(token(before), Some(Token::RParen | Token::DoubleColon))
                || matches!(token(before), Some(Token::Word(w))
                    if w.quote_style.is_some() || w.keyword == Keyword::NoKeyword)
        });
        let cte = closing[k + 1].is_some_and(|end| {
            word(end + 1, &["AS"])
                && (token(end + 2) == Some(&Token::LParen)
                    || word(end + 2, &["MATERIALIZED", "NOT"]))
        });
        if !names && !cte {
            found.push(at);
        }
    }
    found
}

/// Words after which a name followed by `(` is a table, CTE, alias or type.
const RELATION_WORDS: &[&str] = &[
    "AS",
    "COPY",
    "EXISTS",
    "INTO",
    "RECURSIVE",
    "REFERENCES",
    "TABLE",
    "WITH",
];

fn is_string(token: &Token) -> bool {
    matches!(
        token,
        Token::SingleQuotedString(_)
            | Token::DoubleQuotedString(_)
            | Token::TripleSingleQuotedString(_)
            | Token::TripleDoubleQuotedString(_)
            | Token::DollarQuotedString(_)
            | Token::SingleQuotedByteStringLiteral(_)
            | Token::DoubleQuotedByteStringLiteral(_)
            | Token::TripleSingleQuotedByteStringLiteral(_)
            | Token::TripleDoubleQuotedByteStringLiteral(_)
            | Token::SingleQuotedRawStringLiteral(_)
            | Token::DoubleQuotedRawStringLiteral(_)
            | Token::TripleSingleQuotedRawStringLiteral(_)
            | Token::TripleDoubleQuotedRawStringLiteral(_)
            | Token::NationalStringLiteral(_)
            | Token::QuoteDelimitedStringLiteral(_)
            | Token::NationalQuoteDelimitedStringLiteral(_)
            | Token::EscapedStringLiteral(_)
            | Token::UnicodeStringLiteral(_)
            | Token::HexStringLiteral(_)
    )
}

/// Byte offsets of 1-based lines and columns (in characters), read forward from the last
/// one asked for: tokens come in order, so a long line is walked once, not once per token.
pub(crate) struct Offsets<'s> {
    sql: &'s str,
    lines: Vec<usize>,
    line: usize,
    column: usize,
    at: usize,
}

impl<'s> Offsets<'s> {
    pub(crate) fn new(sql: &'s str) -> Self {
        let lines = std::iter::once(0)
            .chain(sql.match_indices('\n').map(|(at, _)| at + 1))
            .collect();
        Offsets {
            sql,
            lines,
            line: 0,
            column: 0,
            at: 0,
        }
    }

    pub(crate) fn offset(&mut self, location: sqlparser::tokenizer::Location) -> Option<usize> {
        let line = usize::try_from(location.line).ok()?.checked_sub(1)?;
        let column = usize::try_from(location.column).ok()?.checked_sub(1)?;
        let start = *self.lines.get(line)?;
        if line != self.line || column < self.column {
            (self.line, self.column, self.at) = (line, 0, start);
        }
        let Some((ahead, _)) = self.sql[self.at..].char_indices().nth(column - self.column) else {
            return Some(self.sql.len());
        };
        self.column = column;
        self.at += ahead;
        Some(self.at)
    }
}

/// Keywords that also name a built-in function: `left` in `left(name, 3)` is a call,
/// `LEFT` in `LEFT JOIN` a keyword.
const CALLED_KEYWORDS: [&str; 3] = ["LEFT", "REPLACE", "RIGHT"];

/// Sorted, for a binary search.
const KEYWORDS: &[&str] = &[
    "ALL",
    "ALTER",
    "ANALYSE",
    "ANALYZE",
    "AND",
    "ANY",
    "ARRAY",
    "AS",
    "ASC",
    "ASYMMETRIC",
    "BETWEEN",
    "BOTH",
    "BY",
    "CASE",
    "CAST",
    "CHECK",
    "COLLATE",
    "CONFLICT",
    "CONSTRAINT",
    "CREATE",
    "CROSS",
    "CURRENT_DATE",
    "CURRENT_TIME",
    "CURRENT_TIMESTAMP",
    "CURRENT_USER",
    "DEFAULT",
    "DELETE",
    "DESC",
    "DISTINCT",
    "DO",
    "DROP",
    "ELSE",
    "END",
    "EXCEPT",
    "EXISTS",
    "FALSE",
    "FETCH",
    "FILTER",
    "FOR",
    "FOREIGN",
    "FROM",
    "FULL",
    "GROUP",
    "HAVING",
    "ILIKE",
    "IN",
    "INNER",
    "INSERT",
    "INTERSECT",
    "INTO",
    "IS",
    "ISNULL",
    "JOIN",
    "LATERAL",
    "LEADING",
    "LEFT",
    "LIKE",
    "LIMIT",
    "LOCALTIME",
    "LOCALTIMESTAMP",
    "MERGE",
    "NATURAL",
    "NOT",
    "NOTHING",
    "NOTNULL",
    "NULL",
    "NULLS",
    "OFFSET",
    "ON",
    "ONLY",
    "OR",
    "ORDER",
    "OUTER",
    "OVER",
    "PARTITION",
    "PRIMARY",
    "RECURSIVE",
    "REFERENCES",
    "REPLACE",
    "RETURNING",
    "RIGHT",
    "SELECT",
    "SESSION_USER",
    "SET",
    "SIMILAR",
    "SOME",
    "SYMMETRIC",
    "TABLE",
    "THEN",
    "TO",
    "TRAILING",
    "TRUE",
    "UNION",
    "UNIQUE",
    "UPDATE",
    "USING",
    "VALUES",
    "VARIADIC",
    "WHEN",
    "WHERE",
    "WINDOW",
    "WITH",
];

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;

    fn colored<'a>(sql: &'a str, dialect: &str) -> Vec<(&'a str, Highlight)> {
        highlight(sql, dialect, None)
            .into_iter()
            .map(|(range, kind)| (&sql[range], kind))
            .collect()
    }

    #[test]
    fn a_long_line_with_many_placeholders() {
        // Each token used to count characters from its line's start and look at every
        // placeholder: quadratic in the line's length.
        let sql = format!(
            "SELECT x\nFROM t WHERE a IN ({})",
            vec!["%s"; 50_000].join(", ")
        );
        let found = colored(&sql, "postgres");
        assert_eq!(found.len(), 4 + 50_000);
        assert_eq!(
            found[3..6],
            [
                ("IN", Highlight::Keyword),
                ("%s", Highlight::Parameter),
                ("%s", Highlight::Parameter)
            ]
        );
    }

    #[test]
    fn keywords_are_sorted() {
        assert!(KEYWORDS.windows(2).all(|pair| pair[0] < pair[1]));
    }

    #[test]
    #[expect(clippy::disallowed_methods, reason = "test reads files")]
    fn the_vs_code_grammars_color_the_same_keywords() {
        for name in ["sql-injection", "sql-injection-multi"] {
            let path = format!(
                "{}/../../../editors/vscode/syntaxes/{name}.tmLanguage.json",
                env!("CARGO_MANIFEST_DIR")
            );
            let grammar = std::fs::read_to_string(&path).expect(&path);
            let alternatives = grammar
                .split_once("(?:ALL|")
                .and_then(|(_, rest)| rest.split_once(')'))
                .map(|(words, _)| {
                    std::iter::once("ALL")
                        .chain(words.split('|'))
                        .collect::<Vec<_>>()
                });
            assert_eq!(alternatives.as_deref(), Some(KEYWORDS), "{path}");
        }
    }

    #[test]
    fn names_that_sqlparser_knows_as_keywords_stay_names() {
        let sql = "SELECT name, status, \"select\", t.order FROM t WHERE type IS NOT NULL";
        let keywords: Vec<_> = colored(sql, "postgres")
            .into_iter()
            .filter(|(_, kind)| *kind == Highlight::Keyword)
            .map(|(text, _)| text)
            .collect();
        assert_eq!(keywords, ["SELECT", "FROM", "WHERE", "IS", "NOT", "NULL"]);
    }

    #[test]
    fn literals_comments_and_operators() {
        assert_eq!(
            colored(
                "SELECT 'a''b', 1.5, data->>'k', x::int /* c\n d */ FROM t;",
                "postgres"
            ),
            [
                ("SELECT", Highlight::Keyword),
                ("'a''b'", Highlight::String),
                ("1.5", Highlight::Number),
                ("->>", Highlight::Operator),
                ("'k'", Highlight::String),
                ("::", Highlight::Operator),
                ("int", Highlight::Type { builtin: false }),
                ("/* c\n d */", Highlight::Comment),
                ("FROM", Highlight::Keyword),
            ]
        );
        assert_eq!(
            colored("SELECT %(id)s % 2, '%s' FROM t", "postgres"),
            [
                ("SELECT", Highlight::Keyword),
                ("%(id)s", Highlight::Parameter),
                ("%", Highlight::Operator),
                ("2", Highlight::Number),
                ("'%s'", Highlight::String),
                ("FROM", Highlight::Keyword),
            ]
        );
        assert_eq!(
            colored("SELECT ? -- é\n", "sqlite"),
            [
                ("SELECT", Highlight::Keyword),
                ("?", Highlight::Parameter),
                ("-- é", Highlight::Comment),
            ]
        );
    }

    #[test]
    fn an_unterminated_token_ends_the_colors() {
        assert_eq!(
            colored("SELECT 1 FROM t WHERE x = 'ab", "postgres"),
            [
                ("SELECT", Highlight::Keyword),
                ("1", Highlight::Number),
                ("FROM", Highlight::Keyword),
                ("WHERE", Highlight::Keyword),
                ("=", Highlight::Operator),
            ]
        );
    }
}
