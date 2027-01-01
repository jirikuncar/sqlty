use std::cell::OnceCell;
use std::ops::Range;

use sqlparser::ast::{Expr, Ident, Value};
use sqlparser::tokenizer::{Location, Token, TokenWithSpan, Tokenizer};

use super::dialect::SqlDialect;
use super::input::Input;

pub(super) fn ident_name(ident: &Ident) -> String {
    match ident.quote_style {
        Some(_) => ident.value.clone(),
        None => ident.value.to_lowercase(),
    }
}

pub(super) fn text_column_name(expr: &Expr, text: &str, dialect: SqlDialect) -> String {
    let mut column = expr;
    while let Expr::Nested(inner) = column {
        column = inner;
    }
    let ident = match column {
        Expr::Identifier(ident) => Some(ident),
        Expr::CompoundIdentifier(parts) => parts.last(),
        _ => None,
    };
    if let Some(ident) = ident {
        return ident.value.clone();
    }
    let literal = match expr {
        Expr::Prefixed { value, .. } => value,
        literal => literal,
    };
    if let (SqlDialect::MySql(_), Expr::Value(value)) = (dialect, literal) {
        if let Value::SingleQuotedString(s)
        | Value::DoubleQuotedString(s)
        | Value::NationalStringLiteral(s) = &value.value
        {
            return s.clone();
        }
    }
    text.to_string()
}

#[derive(Debug)]
pub(super) struct SourceText {
    text: Box<str>,
    respelled: Option<Box<str>>,
    dialect: SqlDialect,
    spelled: OnceCell<Option<Vec<Spelled>>>,
    selects: OnceCell<Option<Vec<(Location, usize)>>>,
}

#[derive(Debug)]
struct Spelled {
    token: Token,
    start: Location,
    at: Range<usize>,
}

impl SourceText {
    pub(super) fn new(input: &Input<'_>, dialect: SqlDialect) -> Self {
        Self {
            text: Box::from(&*input.source),
            respelled: input.respelled().map(Box::from),
            dialect,
            spelled: OnceCell::new(),
            selects: OnceCell::new(),
        }
    }

    fn spelled(&self) -> Option<&[Spelled]> {
        let spell = || {
            let tokens = self.tokens(&self.text)?;
            let mut offsets = Offsets::new(&self.text);
            tokens
                .into_iter()
                .filter(|token| !matches!(token.token, Token::Whitespace(_)))
                .map(|token| {
                    let start = offsets.offset(token.span.start)?;
                    Some(Spelled {
                        at: start..offsets.offset(token.span.end)?,
                        start: token.span.start,
                        token: token.token,
                    })
                })
                .collect()
        };
        self.spelled.get_or_init(spell).as_deref()
    }

    fn tokens(&self, text: &str) -> Option<Vec<TokenWithSpan>> {
        Tokenizer::new(self.dialect.parser_dialect().as_ref(), text)
            .tokenize_with_location()
            .ok()
    }

    fn selects(&self) -> Option<&[(Location, usize)]> {
        let pair = || {
            let spelled = self.spelled()?;
            let written = (0..).zip(spelled);
            let written = written.filter(|(_, token)| is_word(&token.token, &["SELECT"]));
            let parsed = match &self.respelled {
                Some(respelled) => (self.tokens(respelled)?.into_iter())
                    .filter(|token| is_word(&token.token, &["SELECT"]))
                    .map(|token| token.span.start)
                    .collect(),
                None => written.clone().map(|(_, token)| token.start).collect(),
            };
            let parsed: Vec<Location> = parsed;
            Some(parsed.into_iter().zip(written.map(|(at, _)| at)).collect())
        };
        self.selects.get_or_init(pair).as_deref()
    }

    pub(super) fn selected(&self, keyword: Location) -> Option<Vec<&str>> {
        let selects = self.selects()?;
        let nth = selects.binary_search_by_key(&keyword, |(start, _)| *start);
        let (_, at) = selects.get(nth.ok()?)?;
        self.item_texts(self.spelled()?.get(*at..)?)
    }

    pub(super) fn returned(&self) -> Option<Vec<&str>> {
        let spelled = self.spelled()?;
        let mut depth = 0usize;
        let mut found = None;
        for (at, token) in spelled.iter().enumerate() {
            match &token.token {
                Token::LParen => depth += 1,
                Token::RParen => depth = depth.saturating_sub(1),
                word if depth == 0 && is_word(word, &["RETURNING"]) => found = Some(at),
                _ => {}
            }
        }
        self.item_texts(spelled.get(found?..)?)
    }

    fn item_texts(&self, tokens: &[Spelled]) -> Option<Vec<&str>> {
        let mut tokens = tokens.iter().skip(1).peekable();
        while tokens
            .next_if(|token| is_word(&token.token, MODIFIERS))
            .is_some()
        {}
        let mut items = Vec::new();
        let mut item: Option<Range<usize>> = None;
        let (mut depth, mut previous) = (0usize, None);
        for token in tokens {
            match &token.token {
                Token::LParen => depth += 1,
                Token::RParen if depth == 0 => break,
                Token::RParen => depth -= 1,
                Token::SemiColon if depth == 0 => break,
                Token::Comma if depth == 0 => {
                    items.push(self.text.get(item.take()?)?);
                    continue;
                }
                word if depth == 0
                    && is_word(word, CLAUSES)
                    && !(is_word(word, &["FROM"]) && previous == Some("DISTINCT"))
                    && !(self.dialect == SqlDialect::MARIADB
                        && is_word(word, &["FOR"])
                        && previous == Some("VALUE")) =>
                {
                    break
                }
                _ => {}
            }
            previous = match &token.token {
                Token::Word(word) => ["DISTINCT", "VALUE"]
                    .into_iter()
                    .find(|before| word.value.eq_ignore_ascii_case(before)),
                _ => None,
            };
            let start = item.map_or(token.at.start, |item| item.start);
            item = Some(start..token.at.end);
        }
        items.push(self.text.get(item?)?);
        Some(items)
    }
}

fn line_starts(source: &str) -> Vec<usize> {
    std::iter::once(0)
        .chain(source.match_indices('\n').map(|(index, _)| index + 1))
        .collect()
}

pub(crate) struct Offsets<'s> {
    sql: &'s str,
    lines: Vec<usize>,
    line: usize,
    column: usize,
    at: usize,
}

impl<'s> Offsets<'s> {
    pub(crate) fn new(sql: &'s str) -> Self {
        Offsets {
            sql,
            lines: line_starts(sql),
            line: 0,
            column: 0,
            at: 0,
        }
    }

    pub(crate) fn offset(&mut self, location: Location) -> Option<usize> {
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

fn is_word(token: &Token, words: &[&str]) -> bool {
    matches!(token, Token::Word(word) if word.quote_style.is_none()
        && words.iter().any(|w| word.value.eq_ignore_ascii_case(w)))
}

const MODIFIERS: &[&str] = &[
    "ALL",
    "DISTINCT",
    "DISTINCTROW",
    "HIGH_PRIORITY",
    "STRAIGHT_JOIN",
    "SQL_SMALL_RESULT",
    "SQL_BIG_RESULT",
    "SQL_BUFFER_RESULT",
    "SQL_NO_CACHE",
    "SQL_CALC_FOUND_ROWS",
];

const CLAUSES: &[&str] = &[
    "FROM",
    "INTO",
    "WHERE",
    "GROUP",
    "HAVING",
    "WINDOW",
    "ORDER",
    "LIMIT",
    "UNION",
    "EXCEPT",
    "INTERSECT",
    "FOR",
    "LOCK",
    "OFFSET",
];
