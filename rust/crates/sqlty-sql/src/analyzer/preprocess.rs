use std::convert::Infallible;
use std::ops::ControlFlow;
use std::sync::LazyLock;

use regex::Captures;
use sqlparser::ast::{
    Assignment, AssignmentTarget, BinaryOperator, DataType, Expr, Function, FunctionArguments,
    ObjectName, ObjectNamePart, OnConflict, OnConflictAction, OnInsert, Query, Select, SelectItem,
    SetExpr, Statement, TableFactor, Value, ValueWithSpan, Values, Visit, VisitMut, Visitor,
    VisitorMut, WildcardAdditionalOptions,
};
use sqlparser::keywords::Keyword;
use sqlparser::parser::{Parser, ParserError};
use sqlparser::tokenizer::{Location, Token, TokenWithSpan, Tokenizer, Whitespace};

use crate::{pattern, Pattern};

use super::ast::selects_into;
use super::cross_join::reads_beyond;
use super::dialect::SqlDialect;
use super::flavor_ddl::flavored_ddl;
use super::input::{iso_types, parser_input, respelled_words, DO_SELECT};
use super::text_names::Offsets;
use super::tokens::has_pair;

pub(super) static QMARK: Pattern =
    Pattern::new(r#"'(?:[^']|'')*'|"(?:[^"]|"")*"|--[^\n]*|(?s:/\*.*?\*/)|\?[|&]|(\?)"#);

pub(super) static MYSQL_TYPE_FIXES: [(Pattern, &str); 4] = [
    (
        pattern!(r"(?i)\bNATIONAL\s+(?:VARCHAR|(?:CHAR|CHARACTER)\s+VARYING)\b"),
        "NVARCHAR",
    ),
    (pattern!(r"(?i)\bNATIONAL\s+(?:CHAR|CHARACTER)\b"), "NCHAR"),
    (
        pattern!(r"(?i)(?:\s+(?:UN)?SIGNED)?\s+ZEROFILL\b(?:\s+(?:UN)?SIGNED\b)?"),
        " UNSIGNED",
    ),
    (
        pattern!(r"(?i)\b(?:INT3|MIDDLEINT)\b(\s*\(\s*\d+\s*\))?(\s+UNSIGNED\b)"),
        "MEDIUMINT$1$2",
    ),
];

static MYSQL_RARE_TYPES: Pattern = pattern!(r"(?i)NATIONAL|ZEROFILL|INT3|MIDDLEINT");

#[cfg(test)]
thread_local! {
    pub(super) static PARSES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

pub(super) fn parse(sql: &str, dialect: SqlDialect) -> Option<Vec<Statement>> {
    parse_placeholders(sql, dialect).map(|read| read.stmts)
}

pub(super) struct Read {
    pub(super) stmts: Vec<Statement>,
    pub(super) placeholders: Vec<(Location, String)>,
    pub(super) incomplete: bool,
}

pub(super) fn parse_statements(sql: &str, dialect: SqlDialect) -> Option<Read> {
    parse_placeholders(sql, dialect).or_else(|| parse_each(sql, dialect))
}

fn parse_each(sql: &str, dialect: SqlDialect) -> Option<Read> {
    if !may_split(sql) {
        return None;
    }
    let statements = split(tokenize(dialect, sql).ok()?);
    if matches!(statements.as_slice(), [only] if !unchecked(only, dialect)) {
        return None;
    }
    let mut all = Read {
        stmts: Vec::new(),
        placeholders: Vec::new(),
        incomplete: false,
    };
    let mut walk = Prepare::new(sql, dialect);
    for (at, tokens) in statements.into_iter().enumerate() {
        let skipped = unchecked(&tokens, dialect);
        let read = parse_tokens(dialect, tokens).ok();
        match read.and_then(|stmts| checked(stmts, &mut walk)) {
            Some(first) if at == 0 => all = first,
            Some(next) if !all.stmts.is_empty() => all.stmts.extend(next.stmts),
            None if at == 0 && !skipped => return None,
            None => all.incomplete |= !skipped,
            Some(_) => {}
        }
    }
    Some(all)
}

fn checked_statements(
    dialect: SqlDialect,
    sql: &str,
) -> Result<Vec<Vec<TokenWithSpan>>, ParserError> {
    let mut statements = split(tokenize(dialect, sql)?);
    statements.retain(|statement| !unchecked(statement, dialect));
    Ok(statements)
}

fn may_split(sql: &str) -> bool {
    let inner = sql.trim_end().trim_end_matches(';');
    inner.contains(';')
        || inner
            .split(|c: char| !c.is_ascii_alphabetic())
            .any(opens_unchecked)
}

fn split(tokens: Vec<TokenWithSpan>) -> Vec<Vec<TokenWithSpan>> {
    let mut depth = 0usize;
    let lengths: Vec<usize> = tokens
        .split_inclusive(|token| {
            match token.token {
                Token::LParen => depth += 1,
                Token::RParen => depth = depth.saturating_sub(1),
                _ => {}
            }
            token.token == Token::SemiColon && depth == 0
        })
        .map(<[_]>::len)
        .collect();
    let mut tokens = tokens.into_iter();
    lengths
        .into_iter()
        .map(|length| tokens.by_ref().take(length).collect::<Vec<_>>())
        .filter(|statement| significant(statement).any(|token| *token != Token::SemiColon))
        .collect()
}

fn significant(tokens: &[TokenWithSpan]) -> impl Iterator<Item = &Token> {
    tokens
        .iter()
        .map(|token| &token.token)
        .filter(|token| !matches!(token, Token::Whitespace(_)))
}

const UNCHECKED: [&str; 18] = [
    "ALTER",
    "ANALYZE",
    "CHECKPOINT",
    "CLUSTER",
    "COMMENT",
    "CREATE",
    "DROP",
    "GRANT",
    "IMPORT",
    "LOCK",
    "REASSIGN",
    "REFRESH",
    "REINDEX",
    "REPACK",
    "REVOKE",
    "SECURITY",
    "TRUNCATE",
    "VACUUM",
];

fn opens_unchecked(word: &str) -> bool {
    UNCHECKED.iter().any(|name| word.eq_ignore_ascii_case(name))
}

fn unchecked(statement: &[TokenWithSpan], dialect: SqlDialect) -> bool {
    let opens = |token: &Token| matches!(token, Token::Word(word) if word.quote_style.is_none() && opens_unchecked(&word.value));
    significant(statement).next().is_some_and(opens) && !defines_query(statement, dialect)
}

fn defines_query(statement: &[TokenWithSpan], dialect: SqlDialect) -> bool {
    let keywords: Vec<Keyword> = significant(statement)
        .filter(|token| **token != Token::LParen)
        .map(|token| match token {
            Token::Word(word) => word.keyword,
            _ => Keyword::NoKeyword,
        })
        .collect();
    let follows_as = keywords.windows(2).any(|pair| {
        matches!(
            pair,
            [
                Keyword::AS,
                Keyword::SELECT
                    | Keyword::VALUES
                    | Keyword::WITH
                    | Keyword::TABLE
                    | Keyword::EXECUTE
                    | Keyword::FROM
            ]
        )
    });
    follows_as || matches!(dialect, SqlDialect::MySql(_)) && holds_mysql_query(&keywords)
}

fn holds_mysql_query(keywords: &[Keyword]) -> bool {
    keywords.first() == Some(&Keyword::ANALYZE)
        || keywords
            .iter()
            .skip_while(|keyword| **keyword != Keyword::TABLE)
            .any(|keyword| *keyword == Keyword::SELECT)
}

pub(super) fn parse_placeholders(sql: &str, dialect: SqlDialect) -> Option<Read> {
    #[cfg(test)]
    PARSES.with(|n| n.set(n.get() + 1));
    let tokens = tokenize(dialect, sql).ok()?;
    checked(
        parse_tokens(dialect, tokens).ok()?,
        &mut Prepare::new(sql, dialect),
    )
}

fn checked(stmts: Vec<Statement>, walk: &mut Prepare) -> Option<Read> {
    stacker::maybe_grow(PARSE_RED_ZONE, PARSE_SEGMENT, || prepared(stmts, walk))
}

fn prepared(mut stmts: Vec<Statement>, walk: &mut Prepare) -> Option<Read> {
    (walk.depth, walk.chained) = (0, 0);
    walk.placeholders = Some(Vec::new());
    let mut placeholders = Vec::new();
    let broke = stmts.iter_mut().any(|stmt| {
        let broke = stmt.visit(walk).is_break();
        if let Some(first) = walk.placeholders.take() {
            placeholders = first;
        }
        broke
    });
    if broke
        || stmts
            .iter()
            .any(|stmt| rejected_statement(stmt, walk.dialect))
    {
        discard(stmts);
        return None;
    }
    Some(Read {
        stmts,
        placeholders,
        incomplete: false,
    })
}

struct Prepare<'a> {
    sql: &'a str,
    dialect: SqlDialect,
    bare_functions: bool,
    integers: Option<Offsets<'a>>,
    depth: usize,
    chained: usize,
    placeholders: Option<Vec<(Location, String)>>,
}

impl<'a> Prepare<'a> {
    fn new(sql: &'a str, dialect: SqlDialect) -> Self {
        Self {
            sql,
            dialect,
            bare_functions: matches!(dialect, SqlDialect::Postgres(_)) && names_bare_function(sql),
            integers: spells_integers(sql).then(|| Offsets::new(sql)),
            depth: 0,
            chained: 0,
            placeholders: None,
        }
    }
}

impl VisitorMut for Prepare<'_> {
    type Break = ();

    fn pre_visit_statement(&mut self, stmt: &mut Statement) -> ControlFlow<()> {
        if let Statement::Insert(insert) = stmt {
            if let Some(OnInsert::OnConflict(OnConflict {
                action: OnConflictAction::DoUpdate(update),
                ..
            })) = &mut insert.on
            {
                update
                    .assignments
                    .retain(|assignment| !selects_on_conflict(assignment));
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_query(&mut self, query: &mut Query) -> ControlFlow<()> {
        self.chained += set_operations(&query.body);
        if self.chained > MAX_DEPTH {
            ControlFlow::Break(())
        } else {
            ControlFlow::Continue(())
        }
    }

    fn post_visit_query(&mut self, query: &mut Query) -> ControlFlow<()> {
        self.chained -= set_operations(&query.body);
        ControlFlow::Continue(())
    }

    fn post_visit_table_factor(&mut self, factor: &mut TableFactor) -> ControlFlow<()> {
        aliased_join(factor);
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &mut Expr) -> ControlFlow<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH || unsupported(expr, self.dialect) {
            return ControlFlow::Break(());
        }
        if let (Some(found), Expr::Value(value)) = (&mut self.placeholders, &*expr) {
            if let Value::Placeholder(text) = &value.value {
                found.push((value.span.start, text.clone()));
            }
        }
        ControlFlow::Continue(())
    }

    fn post_visit_expr(&mut self, expr: &mut Expr) -> ControlFlow<()> {
        self.depth -= 1;
        if self.bare_functions {
            bare_function(expr);
        }
        if self.dialect == SqlDialect::Sqlite {
            sqlite_is(expr);
        }
        if let Some(offsets) = &mut self.integers {
            integer_literal(expr, self.sql, offsets, self.dialect);
        }
        ControlFlow::Continue(())
    }
}

static SELECT_STAR: LazyLock<Select> = LazyLock::new(|| {
    #[expect(clippy::expect_used, reason = "the template is written in the source")]
    Parser::new(&sqlparser::dialect::GenericDialect {})
        .try_with_sql("SELECT *")
        .and_then(|mut parser| parser.parse_select())
        .expect("a valid template")
});

fn selects_on_conflict(assignment: &Assignment) -> bool {
    matches!(&assignment.target, AssignmentTarget::ColumnName(name)
        if matches!(name.0.as_slice(), [ObjectNamePart::Identifier(ident)]
            if ident.quote_style == Some('"') && ident.value == DO_SELECT))
}

fn aliased_join(factor: &mut TableFactor) {
    let TableFactor::NestedJoin {
        table_with_joins,
        alias: alias @ Some(_),
    } = factor
    else {
        return;
    };
    let from = vec![(**table_with_joins).clone()];
    let lateral = reads_beyond(&from);
    let select = Select {
        projection: vec![SelectItem::Wildcard(WildcardAdditionalOptions::default())],
        from,
        ..SELECT_STAR.clone()
    };
    *factor = TableFactor::Derived {
        lateral,
        subquery: Box::new(Query {
            with: None,
            body: Box::new(SetExpr::Select(Box::new(select))),
            order_by: None,
            limit_clause: None,
            fetch: None,
            locks: vec![],
            for_clause: None,
            settings: None,
            format_clause: None,
            pipe_operators: vec![],
        }),
        alias: alias.take(),
        sample: None,
    };
}

fn spells_integers(sql: &str) -> bool {
    has_pair(sql, |digit, next| {
        let lower = next | 0x20;
        digit.is_ascii_digit()
            & ((next == b'_') | (lower == b'x') | (lower == b'o') | (lower == b'b'))
    }) && sql.as_bytes().windows(3).any(|w| {
        (w[0] == b'0' && matches!(w[1], b'x' | b'X' | b'o' | b'O' | b'b' | b'B'))
            || (w[0].is_ascii_digit() && w[1] == b'_' && w[2].is_ascii_digit())
    })
}

fn integer_literal(expr: &mut Expr, sql: &str, offsets: &mut Offsets<'_>, dialect: SqlDialect) {
    let Expr::Value(ValueWithSpan { value, span }) = expr else {
        return;
    };
    match value {
        Value::Number(digits, _) => match radix(digits) {
            Some((radix, rest)) => {
                if let Ok(n) = u128::from_str_radix(&rest.replace('_', ""), radix) {
                    *digits = n.to_string();
                }
            }
            None => digits.retain(|c| c != '_'),
        },
        Value::HexStringLiteral(hex)
            if dialect == SqlDialect::Sqlite
                && offsets
                    .offset(span.start)
                    .is_some_and(|at| sql[at..].starts_with("0x")) =>
        {
            let hex = hex.replace('_', "");
            let Ok(n) = u64::from_str_radix(&hex, 16) else {
                *value = Value::HexStringLiteral(format!("0x{hex}"));
                return;
            };
            *value = Value::Number(n.cast_signed().to_string(), false);
        }
        _ => {}
    }
}

fn sqlite_is(expr: &mut Expr) {
    let Expr::BinaryOp {
        left,
        op: op @ (BinaryOperator::Is | BinaryOperator::IsNot),
        right,
    } = expr
    else {
        return;
    };
    let taken = |side: &mut Expr| Box::new(std::mem::replace(side, Expr::Tuple(Vec::new())));
    let (left, right) = (taken(left), taken(right));
    *expr = if *op == BinaryOperator::Is {
        Expr::IsNotDistinctFrom(left, right)
    } else {
        Expr::IsDistinctFrom(left, right)
    };
}

fn radix(digits: &str) -> Option<(u32, &str)> {
    let radix = match digits.as_bytes() {
        [b'0', b'x' | b'X', ..] => 16,
        [b'0', b'o' | b'O', ..] => 8,
        [b'0', b'b' | b'B', ..] => 2,
        _ => return None,
    };
    Some((radix, &digits[2..]))
}

fn names_bare_function(sql: &str) -> bool {
    let current = |first, second| (first | 0x20 == b'c') & (second | 0x20 == b'u');
    let system = |first, second| (first | 0x20 == b's') & (second | 0x20 == b'y');
    has_pair(sql, |first, second| {
        current(first, second) | system(first, second)
    }) && sql
        .as_bytes()
        .windows(7)
        .any(|w| w.eq_ignore_ascii_case(b"current") || w.eq_ignore_ascii_case(b"system_"))
}

fn bare_function(expr: &mut Expr) {
    let Expr::Identifier(ident) = expr else {
        return;
    };
    let function = [
        "current_role",
        "current_schema",
        "current_catalog",
        "system_user",
    ]
    .iter()
    .any(|name| ident.value.eq_ignore_ascii_case(name));
    if function && ident.quote_style.is_none() {
        *expr = Expr::Function(Function {
            name: ObjectName::from(vec![ident.clone()]),
            uses_odbc_syntax: false,
            parameters: FunctionArguments::None,
            args: FunctionArguments::None,
            filter: None,
            null_treatment: None,
            over: None,
            within_group: Vec::new(),
        });
    }
}

pub(crate) fn parse_ddl(sql: &str, dialect: SqlDialect) -> Option<Vec<Statement>> {
    let sql = &flavored_ddl(sql, dialect);
    let sql = &iso_types(sql, dialect);
    if dialect == SqlDialect::Sqlite {
        return parse(sql, dialect).or_else(|| parse(&sqlite_type_names(sql)?, dialect));
    }
    if !matches!(dialect, SqlDialect::MySql(_)) {
        return parse(sql, dialect).or_else(|| parse(&respelled_words(sql, dialect)?, dialect));
    }
    if !MYSQL_RARE_TYPES.is_match(sql) {
        return parse(sql, dialect);
    }
    let sql = MYSQL_TYPE_FIXES
        .iter()
        .fold(sql.to_string(), |sql, (pattern, replacement)| {
            pattern.replace_all(&sql, *replacement).into_owned()
        });
    parse(&sql, dialect)
}

pub(crate) fn parse_function_without_hints(sql: &str) -> Option<Vec<Statement>> {
    let sql = iso_types(sql, SqlDialect::POSTGRES);
    let mut tokens = tokenize(SqlDialect::POSTGRES, &sql).ok()?;
    let dialect = SqlDialect::POSTGRES.parser_dialect();
    loop {
        let mut parser = Parser::new(dialect.as_ref()).with_tokens_with_locations(tokens.clone());
        let stmt = on_parse_stack(sql.len(), || parser.parse_statement()).ok()?;
        if matches!(parser.peek_token_ref().token, Token::EOF | Token::SemiColon) {
            return checked(vec![stmt], &mut Prepare::new(&sql, SqlDialect::POSTGRES))
                .map(|read| read.stmts);
        }
        discard(vec![stmt]);
        let at = parser.index();
        let mut hint =
            Parser::new(dialect.as_ref()).with_tokens_with_locations(tokens[at..].to_vec());
        let read = if hint.parse_keyword(Keyword::ROWS) || hint.parse_keyword(Keyword::COST) {
            hint.parse_number().is_ok()
        } else if hint.parse_keyword(Keyword::SUPPORT) {
            hint.parse_object_name(false).is_ok()
        } else {
            hint.parse_keywords(&[Keyword::NOT, Keyword::LEAKPROOF])
                || hint.parse_keyword(Keyword::LEAKPROOF)
        };
        if !read {
            return None;
        }
        tokens.drain(at..at + hint.index());
    }
}

const SQLITE_CONSTRAINTS: [&str; 12] = [
    "AS",
    "CHECK",
    "COLLATE",
    "CONSTRAINT",
    "DEFAULT",
    "GENERATED",
    "NOT",
    "NULL",
    "PRIMARY",
    "REFERENCES",
    "UNIQUE",
    "AUTOINCREMENT",
];

pub(super) fn sqlite_type_names(sql: &str) -> Option<String> {
    static COLUMN: Pattern = Pattern::new(
        r#"(?i)([(,]\s*(?:"[^"]*"|`[^`]*`|\[[^\]]*\]|\w+)\s+)([A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)+)"#,
    );
    let open = sql.find('(')?;
    let mut changed = false;
    let body = &sql[open..];
    let columns = COLUMN.replace_all(body, |caps: &Captures| {
        let words: Vec<&str> = caps[2].split_whitespace().collect();
        let end = words
            .iter()
            .position(|word| SQLITE_CONSTRAINTS.contains(&word.to_ascii_uppercase().as_str()))
            .unwrap_or(words.len());
        let head = &caps[1];
        let column = head
            .trim_start_matches([',', '('])
            .trim()
            .to_ascii_uppercase();
        if end < 2
            || matches!(
                column.as_str(),
                "CONSTRAINT" | "FOREIGN" | "PRIMARY" | "UNIQUE"
            )
        {
            return caps[0].to_string();
        }
        changed = true;
        let rest = words[end..].join(" ");
        format!(
            "{head}{}{}{rest}",
            words[..end].join("_"),
            if rest.is_empty() { "" } else { " " }
        )
    });
    changed.then(|| format!("{}{columns}", &sql[..open]))
}

pub(crate) fn parse_query(sql: &str, dialect: SqlDialect) -> Option<Vec<Statement>> {
    parse_input(parser_input(sql, dialect).text(), dialect)
}

pub(super) fn parse_input(sql: &str, dialect: SqlDialect) -> Option<Vec<Statement>> {
    parse_input_renumbered(sql, dialect)
        .0
        .map(|read| read.stmts)
}

pub(super) fn parse_input_renumbered(
    sql: &str,
    dialect: SqlDialect,
) -> (Option<Read>, Option<Renumbered>) {
    let read = parse_statements(sql, dialect);
    let complete = read.as_ref().is_some_and(|read| !read.incomplete);
    if complete || !may_number(sql, dialect) {
        return (read, None);
    }
    let numbered = numbered_with_growth(sql);
    match (read, parse_statements(&numbered.0, dialect)) {
        (Some(read), None) => (Some(read), None),
        (Some(read), Some(other)) if other.incomplete => (Some(read), None),
        (_, other) => (other, Some(numbered)),
    }
}

fn may_number(sql: &str, dialect: SqlDialect) -> bool {
    matches!(dialect, SqlDialect::Postgres(_)) && sql.contains('?')
}

pub(super) fn unread_statements(
    dialect: SqlDialect,
    sql: &str,
) -> Result<Vec<Vec<TokenWithSpan>>, ParserError> {
    let mut statements = checked_statements(dialect, sql)?;
    if may_number(sql, dialect) {
        let mut numbered = checked_statements(dialect, &numbered_with_growth(sql).0)?.into_iter();
        statements.retain(|_| {
            numbered
                .next()
                .is_none_or(|tokens| parse_tokens(dialect, tokens).is_err())
        });
    }
    Ok(statements)
}

pub(super) fn quoted_end(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if bytes[i] == quote {
            if bytes.get(i + 1) != Some(&quote) {
                return i + 1;
            }
            i += 2;
        } else {
            i += 1;
        }
    }
    bytes.len()
}

pub(super) type Renumbered = (String, Vec<(usize, usize)>);

pub(super) fn numbered_with_growth(sql: &str) -> Renumbered {
    let mut n = 0;
    let mut grown = Vec::new();
    let text = QMARK
        .replace_all(sql, |caps: &Captures| match caps.get(1) {
            Some(mark) => {
                n += 1;
                let numbered = format!("${n}");
                grown.push((mark.start(), numbered.len() - 1));
                numbered
            }
            None => caps[0].to_string(),
        })
        .into_owned();
    (text, grown)
}

pub(super) const MAX_DEPTH: usize = 1000;

const PRESIZED: usize = 512;
const PARSE_RED_ZONE: usize = 2 << 20;
const PARSE_SEGMENT: usize = 8 << 20;
const PARSE_STACK_PER_BYTE: usize = 64;
const MAX_PARSED: usize = 8 << 20;

fn on_parse_stack<T>(
    len: usize,
    parse: impl FnOnce() -> Result<T, ParserError>,
) -> Result<T, ParserError> {
    if len > MAX_PARSED {
        let limit = format!("SQL is longer than {} MiB", MAX_PARSED >> 20);
        return Err(ParserError::ParserError(limit));
    }
    let dropped = len * PARSE_STACK_PER_BYTE;
    stacker::maybe_grow(
        PARSE_RED_ZONE.max(dropped),
        PARSE_SEGMENT.max(dropped),
        parse,
    )
}

fn tokenize(dialect: SqlDialect, sql: &str) -> Result<Vec<TokenWithSpan>, ParserError> {
    if arrays_too_deep(sql, dialect) {
        let error = format!("array types nest more than {MAX_DEPTH} levels deep");
        return Err(ParserError::ParserError(error));
    }
    on_parse_stack(sql.len(), || {
        let mut tokens = Vec::with_capacity((sql.len() / 2 + sql.len() / 8).min(PRESIZED));
        Tokenizer::new(dialect.parser_dialect().as_ref(), sql)
            .tokenize_with_location_into_buf(&mut tokens)?;
        let continued = matches!(dialect, SqlDialect::Postgres(_)) && opens_line_with_quote(sql);
        Ok(if continued {
            join_strings(tokens)
        } else {
            tokens
        })
    })
}

pub(super) fn parse_tokens(
    dialect: SqlDialect,
    tokens: Vec<TokenWithSpan>,
) -> Result<Vec<Statement>, ParserError> {
    on_parse_stack(tokens.len(), || {
        Parser::new(dialect.parser_dialect().as_ref())
            .with_tokens_with_locations(tokens)
            .parse_statements()
    })
}

fn opens_line_with_quote(sql: &str) -> bool {
    sql.lines()
        .skip(1)
        .any(|line| line.trim_start().starts_with('\''))
}

fn join_strings(tokens: Vec<TokenWithSpan>) -> Vec<TokenWithSpan> {
    let mut joined: Vec<TokenWithSpan> = Vec::with_capacity(tokens.len());
    let mut literal = None;
    let mut broken = false;
    for token in tokens {
        match &token.token {
            Token::Whitespace(Whitespace::Newline | Whitespace::SingleLineComment { .. }) => {
                broken = true;
            }
            Token::Whitespace(Whitespace::Space | Whitespace::Tab) => {}
            Token::SingleQuotedString(more) => {
                let start = literal.filter(|_| broken);
                broken = false;
                if let Some(TokenWithSpan {
                    token: Token::SingleQuotedString(text),
                    span,
                }) = start.and_then(|at: usize| joined.get_mut(at))
                {
                    text.push_str(more);
                    span.end = token.span.end;
                    joined.truncate(start.map_or(0, |at| at + 1));
                    continue;
                }
                literal = Some(joined.len());
            }
            _ => literal = None,
        }
        joined.push(token);
    }
    joined
}

pub(crate) fn arrays_too_deep(sql: &str, dialect: SqlDialect) -> bool {
    let brackets = sql.bytes().filter(|byte| *byte == b'[').count();
    let tokens = (brackets > MAX_DEPTH)
        .then(|| Tokenizer::new(dialect.parser_dialect().as_ref(), sql).tokenize());
    let (mut closed, mut dimensions) = (false, 0);
    tokens.into_iter().flatten().flatten().any(|token| {
        match token {
            Token::Whitespace(_) => return false,
            Token::LBracket if closed => dimensions += 1,
            Token::LBracket => dimensions = 1,
            _ => {}
        }
        closed = token == Token::RBracket;
        dimensions > MAX_DEPTH
    })
}

pub(super) enum TooDeep {
    Expressions,
    SetOperations,
}

pub(super) fn too_deep(stmts: Vec<Statement>) -> Option<TooDeep> {
    struct Depth {
        nested: usize,
        chained: usize,
    }
    impl Visitor for Depth {
        type Break = TooDeep;

        fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<TooDeep> {
            self.chained += set_operations(&query.body);
            if self.chained > MAX_DEPTH {
                ControlFlow::Break(TooDeep::SetOperations)
            } else {
                ControlFlow::Continue(())
            }
        }

        fn post_visit_query(&mut self, query: &Query) -> ControlFlow<TooDeep> {
            self.chained -= set_operations(&query.body);
            ControlFlow::Continue(())
        }

        fn pre_visit_expr(&mut self, _expr: &Expr) -> ControlFlow<TooDeep> {
            self.nested += 1;
            if self.nested > MAX_DEPTH {
                ControlFlow::Break(TooDeep::Expressions)
            } else {
                ControlFlow::Continue(())
            }
        }

        fn post_visit_expr(&mut self, _expr: &Expr) -> ControlFlow<TooDeep> {
            self.nested -= 1;
            ControlFlow::Continue(())
        }
    }
    let mut depth = Depth {
        nested: 0,
        chained: 0,
    };
    stacker::maybe_grow(PARSE_RED_ZONE, PARSE_SEGMENT, || {
        let found = stmts
            .iter()
            .find_map(|stmt| stmt.visit(&mut depth).break_value());
        discard(stmts);
        found
    })
}

fn set_operations(body: &SetExpr) -> usize {
    let mut pending = vec![body];
    let mut count = 0;
    while let Some(body) = pending.pop() {
        if let SetExpr::SetOperation { left, right, .. } = body {
            count += 1;
            pending.extend([&**left, &**right]);
        }
    }
    count
}

#[derive(Default)]
struct Detach {
    entered: bool,
    exprs: Vec<Expr>,
    bodies: Vec<SetExpr>,
}

impl VisitorMut for Detach {
    type Break = Infallible;

    fn pre_visit_query(&mut self, query: &mut Query) -> ControlFlow<Infallible> {
        self.bodies
            .push(std::mem::replace(&mut *query.body, empty()));
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &mut Expr) -> ControlFlow<Infallible> {
        if !std::mem::take(&mut self.entered) {
            self.exprs
                .push(std::mem::replace(expr, Expr::Tuple(Vec::new())));
        }
        ControlFlow::Continue(())
    }
}

fn discard(mut stmts: Vec<Statement>) {
    let mut detach = Detach::default();
    let _ = VisitMut::visit(&mut stmts, &mut detach);
    loop {
        if let Some(body) = detach.bodies.pop() {
            match body {
                SetExpr::SetOperation { left, right, .. } => detach.bodies.extend([*left, *right]),
                mut operand => {
                    let _ = VisitMut::visit(&mut operand, &mut detach);
                }
            }
        } else if let Some(mut expr) = detach.exprs.pop() {
            detach.entered = true;
            let _ = VisitMut::visit(&mut expr, &mut detach);
        } else {
            return;
        }
    }
}

fn empty() -> SetExpr {
    SetExpr::Values(Values {
        explicit_row: false,
        value_keyword: false,
        rows: Vec::new(),
    })
}

fn foreign(data_type: &DataType, dialect: SqlDialect) -> bool {
    !matches!(dialect, SqlDialect::MySql(_))
        && matches!(
            data_type,
            DataType::Set(_) | DataType::SignedInteger | DataType::UnsignedInteger
        )
}

fn unsupported(expr: &Expr, dialect: SqlDialect) -> bool {
    match expr {
        Expr::Function(func) => {
            matches!(func.name.0.as_slice(), [part] if part.as_ident().is_some_and(|ident| {
                ident.quote_style.is_none() && ident.value.eq_ignore_ascii_case("CAST")
            }))
        }
        Expr::Cast { data_type, .. } => foreign(data_type, dialect),
        _ => false,
    }
}

fn rejected_statement(stmt: &Statement, dialect: SqlDialect) -> bool {
    matches!(stmt, Statement::CreateTable(create)
        if create.columns.iter().any(|col| foreign(&col.data_type, dialect)))
        || matches!(stmt, Statement::Query(query)
            if dialect == SqlDialect::Sqlite && selects_into(&query.body))
        || matches!(dialect, SqlDialect::MySql(_)) && assigns_tuple(stmt)
}

fn assigns_tuple(stmt: &Statement) -> bool {
    let tuple = |assignments: &[Assignment]| {
        assignments
            .iter()
            .any(|a| matches!(a.target, AssignmentTarget::Tuple(_)))
    };
    match stmt {
        Statement::Update(update) => tuple(&update.assignments),
        Statement::Insert(insert) => {
            tuple(&insert.assignments)
                || matches!(&insert.on, Some(OnInsert::DuplicateKeyUpdate(on)) if tuple(on))
        }
        Statement::Query(query) => {
            matches!(query.body.as_ref(), SetExpr::Update(inner) if assigns_tuple(inner))
        }
        _ => false,
    }
}

pub(super) fn parse_first(sql: &str, dialect: SqlDialect) -> Option<Statement> {
    parse_query(sql, dialect)?.into_iter().next()
}
