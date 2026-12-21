//! Client-side query placeholders, rewritten to the numbered `$N` form sqlparser reads.
//!
//! Drivers disagree on how a query takes its arguments:
//!
//! | Style | Spelling | Used by |
//! |-------|----------|---------|
//! | format | `%s`, `%b`, `%t` | psycopg, MySQL drivers |
//! | pyformat | `%(name)s` | psycopg, MySQL drivers |
//! | numeric | `$1` | asyncpg, PostgreSQL |
//! | qmark | `?`, `?NNN` | sqlite3, MySQL |
//! | named | `:name` | sqlite3, SQLAlchemy's `text()` |
//!
//! [`rewrite`] turns the others, and SQLite's `@name` and `$name`, into numbered
//! placeholders (`$N` in PostgreSQL, else `?N`) and reports the name of each parameter, so
//! the analyzer reads every style the same way.
//! Quoted strings, quoted identifiers and comments are skipped, so a `?` or `:name` there
//! is text, and `%%` becomes `%`.

use std::collections::HashMap;

/// Which of the ambiguous spellings are placeholders.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Styles {
    /// `?` and `?NNN`. In PostgreSQL `?` is also a JSONB operator.
    pub question_marks: bool,
    /// `:name`.
    pub colon_names: bool,
    /// `@name` and `$name` (SQLite).
    pub sigil_names: bool,
    /// `@name` as pgx's `NamedArgs` reads it: any `@` before a name, with written `$N`
    /// listed and dollar quotes skipped.
    pub pgx_names: bool,
    /// Respell as `$N`, which only PostgreSQL's parser reads as a placeholder; else as `?N`,
    /// which every dialect's does.
    pub dollar_numbers: bool,
    /// A backslash escapes the next character in a string (MySQL). `E'...'` strings do
    /// in every dialect.
    pub backslash_escapes: bool,
}

impl Styles {
    pub(crate) fn number(self, number: usize) -> String {
        let sigil = if self.dollar_numbers { '$' } else { '?' };
        format!("{sigil}{number}")
    }
}

/// A query with its placeholders numbered.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Rewritten {
    /// The query with `%s`, `%(name)s`, `?` and `:name` respelled `$N` (or `?N`, see
    /// [`Styles::dollar_numbers`]).
    pub text: String,
    /// Name of `$1`, `$2`, ... as far as the rewrite numbered them: `None` for a positional
    /// placeholder. `$N` written in the query are not listed.
    pub names: Vec<Option<String>>,
    /// Where each placeholder was in the query, and its number.
    pub numbered: Vec<(std::ops::Range<usize>, usize)>,
}

/// `sql` with its placeholders respelled `$N` or `?N` (see [`Styles::dollar_numbers`]),
/// numbered in order of appearance; a name used again keeps its number.
///
/// # Examples
///
/// ```
/// use sqlty_sql::placeholders::{rewrite, Styles};
///
/// let styles = Styles { dollar_numbers: true, ..Styles::default() };
/// let found = rewrite("SELECT %(id)s, %s, %(id)s", styles);
/// assert_eq!(found.text, "SELECT $1, $2, $1");
/// assert_eq!(found.names, [Some("id".to_string()), None]);
/// ```
pub fn rewrite(sql: &str, styles: Styles) -> Rewritten {
    let mut out = String::with_capacity(sql.len() + 8);
    let mut names: Vec<Option<String>> = Vec::new();
    let mut named: HashMap<String, usize> = HashMap::new();
    let mut numbered = Vec::new();
    let mut copied = 0;
    scan(sql, styles, |at, end, token| {
        out.push_str(&sql[copied..at]);
        let number = match token {
            Token::Percent => {
                out.push('%');
                copied = end;
                return;
            }
            Token::Positional => {
                names.push(None);
                names.len()
            }
            Token::Numbered(number) => number,
            Token::Named(name) => *named.entry(name.to_string()).or_insert_with(|| {
                names.push(Some(name.to_string()));
                names.len()
            }),
        };
        out.push_str(&styles.number(number));
        numbered.push((at..end, number));
        copied = end;
    });
    out.push_str(&sql[copied..]);
    Rewritten {
        text: out,
        names,
        numbered,
    }
}

/// `sql` with pgx's `@name` placeholders respelled `$N`, as pgx's `NamedArgs` rewrite does:
/// `@`, then an ASCII letter or `_`, then ASCII letters, digits or `_`, outside strings,
/// quoted identifiers, dollar quotes and comments; a name used again keeps its number.
/// `$N` written in the query stays and is listed in `numbered`, as pgx leaves it.
///
/// ```
/// use sqlty_sql::placeholders::pgx_names;
///
/// let found = pgx_names("SELECT @a, $1, @b, @a, '@c', $$@d$$, x @@y, @ 1, a@>b");
/// assert_eq!(found.text, "SELECT $1, $1, $2, $1, '@c', $$@d$$, x @$3, @ 1, a@>b");
/// assert_eq!(found.names, [Some("a".to_string()), Some("b".to_string()), Some("y".to_string())]);
/// ```
pub fn pgx_names(sql: &str) -> Rewritten {
    rewrite(
        sql,
        Styles {
            pgx_names: true,
            dollar_numbers: true,
            ..Styles::default()
        },
    )
}

fn pgx_name(sql: &str, at: usize) -> Option<(usize, Token<'_>)> {
    name_after(sql, at).map(|(end, name)| (end, Token::Named(name)))
}

fn name_after(sql: &str, at: usize) -> Option<(usize, &str)> {
    let rest = sql.get(at + 1..)?;
    if !rest.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_') {
        return None;
    }
    let len = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    Some((at + 1 + len, rest.get(..len)?))
}

fn dollar_number(sql: &str, at: usize) -> Option<(usize, Token<'_>)> {
    if in_identifier(sql.as_bytes(), at) {
        return None;
    }
    let rest = sql.get(at + 1..)?;
    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();
    let number = rest.get(..digits)?.parse().ok()?;
    Some((at + 1 + digits, Token::Numbered(number)))
}

fn in_identifier(bytes: &[u8], at: usize) -> bool {
    at.checked_sub(1)
        .and_then(|before| bytes.get(before))
        .is_some_and(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'$'))
}

fn dollar_quote_end(sql: &str, at: usize) -> Option<usize> {
    if in_identifier(sql.as_bytes(), at) {
        return None;
    }
    let rest = sql.get(at + 1..)?;
    let tag_len = rest
        .bytes()
        .take_while(|b| b.is_ascii_alphanumeric() || *b == b'_')
        .count();
    let tag_end = at + 1 + tag_len;
    if sql.as_bytes().get(tag_end) != Some(&b'$') || rest.starts_with(|c: char| c.is_ascii_digit())
    {
        return None;
    }
    let tag = sql.get(at..=tag_end)?;
    let body = tag_end + 1;
    Some(
        sql.get(body..)?
            .find(tag)
            .map_or(sql.len(), |n| body + n + tag.len()),
    )
}

pub(crate) fn repeats_name(sql: &str, styles: Styles) -> bool {
    let mut seen = std::collections::HashSet::new();
    let mut repeated = false;
    scan(sql, styles, |_, _, token| {
        if let Token::Named(name) = token {
            repeated |= !seen.insert(name);
        }
    });
    repeated
}

/// The byte ranges of the `%s` and `%(name)s` placeholders of `sql`, which sqlparser reads
/// as the `%` operator; `%%` is not one.
///
/// ```
/// use sqlty_sql::placeholders::percent_placeholders;
///
/// assert_eq!(percent_placeholders("SELECT %s, %(id)s, 5 %% 2"), [7..9, 11..17]);
/// ```
pub fn percent_placeholders(sql: &str) -> Vec<std::ops::Range<usize>> {
    percent_placeholders_in(sql, false)
}

/// [`percent_placeholders`], where a backslash escapes the next character in a string when
/// `backslash_escapes` holds (MySQL).
///
/// ```
/// use sqlty_sql::placeholders::percent_placeholders_in;
///
/// assert_eq!(percent_placeholders_in(r"SELECT 'O\'s', %s", true), [15..17]);
/// assert!(percent_placeholders_in(r"SELECT 'O\'s', %s", false).is_empty());
/// ```
pub fn percent_placeholders_in(sql: &str, backslash_escapes: bool) -> Vec<std::ops::Range<usize>> {
    let mut found = Vec::new();
    let styles = Styles {
        backslash_escapes,
        ..Styles::default()
    };
    scan(sql, styles, |at, end, token| {
        if !matches!(token, Token::Percent) {
            found.push(at..end);
        }
    });
    found
}

/// Whether `sql` writes a `::` outside its strings, quoted identifiers and comments, which a
/// driver that binds `:name` itself may read as an escaped `:`.
///
/// ```
/// use sqlty_sql::placeholders::has_double_colon;
///
/// assert!(has_double_colon("SELECT :id::int"));
/// assert!(!has_double_colon("SELECT '::' -- ::"));
/// ```
pub fn has_double_colon(sql: &str) -> bool {
    let bytes = sql.as_bytes();
    let mut i = 0;
    while let Some(&byte) = bytes.get(i) {
        i = match (byte, bytes.get(i + 1)) {
            (b'\'', _) => quoted_end(bytes, i, escape_string(bytes, i)),
            (b'"' | b'`', _) => quoted_end(bytes, i, false),
            (b'-', Some(b'-')) => line_end(bytes, i),
            (b'/', Some(b'*')) => block_comment_end(bytes, i),
            (b':', Some(b':')) => return true,
            _ => i + 1,
        };
    }
    false
}

fn scan<'s>(sql: &'s str, styles: Styles, mut found: impl FnMut(usize, usize, Token<'s>)) {
    let bytes = sql.as_bytes();
    let mut i = 0;
    while i < bytes.len() {
        let skip_to = match bytes[i] {
            b'\'' => Some(quoted_end(
                bytes,
                i,
                styles.backslash_escapes || escape_string(bytes, i),
            )),
            b'"' => Some(quoted_end(bytes, i, styles.backslash_escapes)),
            b'`' => Some(quoted_end(bytes, i, false)),
            b'-' if bytes.get(i + 1) == Some(&b'-') && styles.pgx_names => {
                Some(line_end_at(bytes, i, b"\n\r"))
            }
            b'-' if bytes.get(i + 1) == Some(&b'-') => Some(line_end(bytes, i)),
            b'/' if bytes.get(i + 1) == Some(&b'*') && styles.pgx_names => {
                Some(crate::ddl::block_comment_end(bytes, i))
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => Some(block_comment_end(bytes, i)),
            b'$' if styles.pgx_names => dollar_quote_end(sql, i),
            _ => None,
        };
        if let Some(end) = skip_to {
            i = end;
            continue;
        }
        let placeholder = match bytes[i] {
            b'@' if styles.pgx_names => pgx_name(sql, i),
            b'$' if styles.pgx_names => dollar_number(sql, i),
            b'%' => percent(sql, i),
            b'?' if styles.question_marks && !matches!(bytes.get(i + 1), Some(b'|' | b'&')) => {
                question_mark(sql, i)
            }
            b':' if styles.colon_names => colon_name(sql, i),
            b'@' | b'$' if styles.sigil_names => colon_name(sql, i),
            _ => None,
        };
        let Some((end, token)) = placeholder else {
            i += 1;
            continue;
        };
        found(i, end, token);
        i = end;
    }
}

enum Token<'a> {
    Percent,
    Positional,
    Numbered(usize),
    Named(&'a str),
}

fn percent(sql: &str, at: usize) -> Option<(usize, Token<'_>)> {
    let rest = &sql[at + 1..];
    match rest.as_bytes().first()? {
        b'%' => Some((at + 2, Token::Percent)),
        b's' | b'b' | b't' => Some((at + 2, Token::Positional)),
        b'(' => {
            let close = rest.find(')')?;
            let name = &rest[1..close];
            matches!(rest.as_bytes().get(close + 1), Some(b's' | b'b' | b't'))
                .then_some(())
                .filter(|()| is_name(name))?;
            Some((at + 1 + close + 2, Token::Named(name)))
        }
        _ => None,
    }
}

fn question_mark(sql: &str, at: usize) -> Option<(usize, Token<'_>)> {
    let digits = sql[at + 1..].bytes().take_while(u8::is_ascii_digit).count();
    if digits == 0 {
        return Some((at + 1, Token::Positional));
    }
    let number = sql[at + 1..at + 1 + digits]
        .parse()
        .ok()
        .filter(|n| *n > 0)?;
    Some((at + 1 + digits, Token::Numbered(number)))
}

fn colon_name(sql: &str, at: usize) -> Option<(usize, Token<'_>)> {
    let bytes = sql.as_bytes();
    if at > 0
        && (matches!(bytes[at - 1], b':' | b'_' | b'$' | b'\\')
            || bytes[at - 1].is_ascii_alphanumeric())
    {
        return None;
    }
    let (end, name) = name_after(sql, at)?;
    if bytes.get(end) == Some(&b':') {
        return None;
    }
    Some((end, Token::Named(name)))
}

fn is_name(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_alphanumeric() || c == '_')
}

fn escape_string(bytes: &[u8], at: usize) -> bool {
    at > 0
        && matches!(bytes[at - 1], b'E' | b'e')
        && (at == 1 || !(bytes[at - 2].is_ascii_alphanumeric() || bytes[at - 2] == b'_'))
}

fn quoted_end(bytes: &[u8], start: usize, backslashes: bool) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        if backslashes && bytes[i] == b'\\' {
            i += 2;
        } else if bytes[i] == quote {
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

fn line_end(bytes: &[u8], start: usize) -> usize {
    line_end_at(bytes, start, b"\n")
}

fn line_end_at(bytes: &[u8], start: usize, ends: &[u8]) -> usize {
    bytes[start..]
        .iter()
        .position(|b| ends.contains(b))
        .map_or(bytes.len(), |n| start + n)
}

fn block_comment_end(bytes: &[u8], start: usize) -> usize {
    bytes[start + 2..]
        .windows(2)
        .position(|w| w == b"*/")
        .map_or(bytes.len(), |n| start + 2 + n + 2)
}
