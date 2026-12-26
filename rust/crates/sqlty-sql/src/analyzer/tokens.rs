use std::borrow::Cow;

use super::dialect::SqlDialect;
use super::preprocess::quoted_end;
use crate::ddl::{class, run_end, Class};

pub(super) fn is_word(byte: u8) -> bool {
    class(byte) == Class::Word
}

pub(super) fn has_pair(sql: &str, hit: impl Fn(u8, u8) -> bool) -> bool {
    sql.as_bytes()
        .array_windows()
        .fold(false, |found, &[first, second]| found | hit(first, second))
}

pub(super) type Edit = (usize, usize, String);

pub(super) fn apply(sql: &str, mut edits: Vec<Edit>) -> Cow<'_, str> {
    if edits.is_empty() {
        return Cow::Borrowed(sql);
    }
    edits.sort_by_key(|&(start, end, _)| (start, end));
    let (mut out, mut last) = (String::with_capacity(sql.len() + 32), 0);
    for (start, end, text) in edits {
        if start < last {
            continue;
        }
        out.push_str(&sql[last..start]);
        out.push_str(&text);
        last = end;
    }
    out.push_str(&sql[last..]);
    Cow::Owned(out)
}

pub(super) fn arguments(tokens: &[Token], open: usize) -> Vec<usize> {
    let mut depth = 0;
    let mut inside = Vec::new();
    for (j, token) in tokens.iter().enumerate().skip(open) {
        match token.kind {
            Kind::Open => depth += 1,
            Kind::Close if depth == 1 => break,
            Kind::Close => depth -= 1,
            _ if depth == 1 => inside.push(j),
            _ => {}
        }
    }
    inside
}

pub(super) fn closing(tokens: &[Token], open: usize) -> Option<usize> {
    let mut depth = 0;
    tokens.iter().enumerate().skip(open).find_map(|(j, token)| {
        match token.kind {
            Kind::Open => depth += 1,
            Kind::Close => depth -= 1,
            _ => {}
        }
        (depth == 0).then_some(j)
    })
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    Word,
    Open,
    Close,
    Comma,
    Other,
}

pub(super) struct Token {
    pub(super) kind: Kind,
    pub(super) start: usize,
    pub(super) end: usize,
}

pub(super) fn dollar_tag(sql: &str) -> Option<&str> {
    let rest = sql.strip_prefix('$')?;
    let end = rest.find('$')?;
    let tag = &rest[..end];
    let valid = tag
        .bytes()
        .enumerate()
        .all(|(k, b)| b == b'_' || b.is_ascii_alphabetic() || (k > 0 && b.is_ascii_digit()));
    valid.then(|| &sql[..end + 2])
}

pub(super) fn tokens(sql: &str, dialect: SqlDialect) -> Vec<Token> {
    let bytes = sql.as_bytes();
    let mut tokens = Vec::with_capacity(sql.len() / 4);
    let mut i = 0;
    while i < bytes.len() {
        let start = i;
        let kind = match bytes[i] {
            b if is_word(b) => {
                i = run_end(bytes, i, is_word);
                Kind::Word
            }
            b if class(b) == Class::Space => {
                i += 1;
                continue;
            }
            b'-' if bytes.get(i + 1) == Some(&b'-') => {
                i = sql[i..].find('\n').map_or(bytes.len(), |n| i + n);
                continue;
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = sql[i + 2..].find("*/").map_or(bytes.len(), |n| i + n + 4);
                continue;
            }
            b'\'' | b'"' if matches!(dialect, SqlDialect::MySql(_)) => {
                i = escaped_end(bytes, i);
                Kind::Other
            }
            b'\''
                if i > 0
                    && bytes[i - 1].eq_ignore_ascii_case(&b'e')
                    && (i == 1 || !is_word(bytes[i - 2])) =>
            {
                i = escaped_end(bytes, i);
                Kind::Other
            }
            b'\'' | b'"' | b'`' => {
                i = quoted_end(bytes, i);
                Kind::Other
            }
            b'$' if dollar_tag(&sql[i..]).is_some() => {
                let tag = dollar_tag(&sql[i..]).unwrap_or_default();
                let body = i + tag.len();
                i = sql[body..]
                    .find(tag)
                    .map_or(bytes.len(), |n| body + n + tag.len());
                Kind::Other
            }
            b'(' => {
                i += 1;
                Kind::Open
            }
            b')' => {
                i += 1;
                Kind::Close
            }
            b',' => {
                i += 1;
                Kind::Comma
            }
            _ => {
                i += 1;
                Kind::Other
            }
        };
        tokens.push(Token {
            kind,
            start,
            end: i,
        });
    }
    tokens
}

fn escaped_end(bytes: &[u8], start: usize) -> usize {
    let quote = bytes[start];
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b if b == quote && bytes.get(i + 1) == Some(&quote) => i += 2,
            b if b == quote => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}
