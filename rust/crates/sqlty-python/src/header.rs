use std::ops::Range;
use std::sync::LazyLock;

use regex::Regex;

use crate::edit::Edit;
use crate::tokens::{string_at, tokenize, Kind, Token};

static CODING: LazyLock<Regex> = LazyLock::new(|| sqlty_sql::regex(r"^#.*?coding[:=]"));

pub(crate) fn insert_imports(source: &str, imports: &[String]) -> String {
    let edit = import_edit(source, imports);
    format!(
        "{}{}{}",
        &source[..edit.range.start],
        edit.replacement,
        &source[edit.range.end..]
    )
}

pub(crate) fn import_edit(source: &str, imports: &[String]) -> Edit {
    let at = header_end(source);
    if at > 0 && !source[..at].ends_with('\n') {
        return Edit::new(
            at..at,
            imports
                .iter()
                .map(|import| format!("; {import}"))
                .collect::<String>(),
        );
    }
    let eol = line_ending(source, at);
    let blank = source[at..]
        .split_inclusive('\n')
        .take_while(|line| line.trim().is_empty() && line.ends_with('\n'))
        .map(str::len)
        .sum::<usize>();
    if at == 0 || blank == 0 {
        return Edit::new(at..at, format!("{}{eol}", imports.join(eol)));
    }
    let next = source[at + blank..].trim_start();
    let gap = if next.is_empty() || next.starts_with("import ") || next.starts_with("from ") {
        ""
    } else {
        eol
    };
    Edit::new(
        at + blank..at + blank,
        format!("{}{eol}{gap}", imports.join(eol)),
    )
}

pub(crate) fn line_ending(source: &str, at: usize) -> &'static str {
    let end = source[at..]
        .find('\n')
        .map(|i| at + i)
        .or_else(|| source[..at].rfind('\n'));
    if end.is_some_and(|i| source[..i].ends_with('\r')) {
        "\r\n"
    } else {
        "\n"
    }
}

pub(crate) fn string_spans(source: &str) -> Vec<Range<usize>> {
    spans_of_strings(&tokenize(source))
}

fn spans_of_strings(tokens: &[Token]) -> Vec<Range<usize>> {
    tokens
        .iter()
        .filter(|token| token.kind == Kind::Str)
        .map(|token| token.span.clone())
        .collect()
}

pub(crate) fn lines_in_strings(source: &str) -> impl Iterator<Item = (&str, bool)> {
    token_lines(source, &tokenize(source))
}

pub(crate) fn token_lines<'s>(
    source: &'s str,
    tokens: &[Token],
) -> impl Iterator<Item = (&'s str, bool)> + use<'s> {
    let strings = spans_of_strings(tokens);
    let mut at = 0;
    source.split_inclusive('\n').map(move |line| {
        let start = at;
        at += line.len();
        let before = strings.partition_point(|span| span.start < start);
        (line, before > 0 && strings[before - 1].end > start)
    })
}

pub(crate) fn has_import(source: &str, import_str: &str) -> bool {
    lines_in_strings(source).any(|(line, quoted)| !quoted && line.trim_end() == import_str)
}

pub(crate) fn header_end(source: &str) -> usize {
    header(source).0
}

fn header(source: &str) -> (usize, Option<usize>) {
    let line_end_at = |from: usize| {
        source[from..]
            .find('\n')
            .map_or(source.len(), |i| from + i + 1)
    };
    let (mut pos, mut end, mut lineno) = (0, 0, 0);
    let mut stmt = None;
    let mut docstring = true;
    while pos < source.len() {
        let mut line_end = line_end_at(pos);
        let line = source[pos..line_end].trim();
        lineno += 1;
        if line.is_empty() || line.starts_with('#') {
            if (pos == 0 && line.starts_with("#!")) || (lineno <= 2 && CODING.is_match(line)) {
                end = line_end;
            }
            pos = line_end;
            continue;
        }
        if docstring {
            if let Some((close, close_line_end)) = docstring_end(source, pos) {
                docstring = false;
                stmt = Some(close);
                pos = close_line_end;
                end = close_line_end;
                continue;
            }
        }
        if !line.starts_with("from __future__ import") {
            break;
        }
        docstring = false;
        if line.contains('(') && !line.contains(')') {
            line_end = source[pos..]
                .find(')')
                .map_or(source.len(), |i| line_end_at(pos + i));
        }
        let last = source[..line_end].trim_end_matches(['\n', '\r']);
        let last_start = last.rfind('\n').map_or(0, |i| i + 1);
        let code = last[last_start..].split('#').next().unwrap_or_default();
        let statement = code.match_indices(';').map(|(at, _)| at).find(|&at| {
            let next = code[at + 1..].trim_start();
            !next.is_empty() && !next.starts_with("from __future__ import")
        });
        if let Some(semicolon) = statement {
            end = last_start + semicolon;
            stmt = Some(end);
            break;
        }
        stmt = Some(last_start + code.trim_end().len());
        pos = line_end;
        end = line_end;
    }
    (end, stmt)
}

pub(crate) fn insert_inline(source: &str, imports: &str) -> String {
    let (mut pos, stmt) = header(source);
    if let Some(end) = stmt {
        return format!("{}; {}{}", &source[..end], imports, &source[end..]);
    }
    let first_line_end = source.find('\n').map_or(source.len(), |i| i + 1);
    let mut spare = None;
    while pos < source.len() {
        let line_end = source[pos..]
            .find('\n')
            .map_or(source.len(), |i| pos + i + 1);
        let line = source[pos..line_end].trim();
        if !line.is_empty() && !line.starts_with('#') {
            break;
        }
        if pos >= first_line_end && spare.is_none() {
            spare = Some((pos, if line.is_empty() { "" } else { "  " }));
        }
        pos = line_end;
    }
    let line = source[pos..].lines().next().unwrap_or_default();
    if let Some(close) =
        string_end(source, pos).filter(|&c| source[c..].trim_start().starts_with(';'))
    {
        return format!("{}; {}{}", &source[..close], imports, &source[close..]);
    }
    let (at, text) = match spare {
        _ if !is_compound(line) => (pos, format!("{imports}; ")),
        Some((at, sep)) => (at, format!("{imports}{sep}")),
        None => (pos, format!("{imports}{}", line_ending(source, pos))),
    };
    format!("{}{}{}", &source[..at], text, &source[at..])
}

pub(crate) fn is_compound(line: &str) -> bool {
    let word = line
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default();
    line.starts_with('@')
        || matches!(
            word,
            "def"
                | "class"
                | "if"
                | "elif"
                | "else"
                | "for"
                | "while"
                | "with"
                | "try"
                | "except"
                | "finally"
                | "async"
        )
        || (word == "match"
            && line
                .split('#')
                .next()
                .unwrap_or_default()
                .trim_end()
                .ends_with(':'))
}

fn string_end(source: &str, pos: usize) -> Option<usize> {
    let prefix = source[pos..].trim_start_matches(|c: char| c.is_ascii_alphabetic());
    let prefix = &source[pos..source.len() - prefix.len()];
    string_at(source, pos).filter(|_| matches!(prefix, "" | "r" | "R" | "u" | "U"))
}

fn docstring_end(source: &str, pos: usize) -> Option<(usize, usize)> {
    let close = string_end(source, pos)?;
    let rest_end = source[close..]
        .find('\n')
        .map_or(source.len(), |n| close + n);
    let rest = source[close..rest_end].trim();
    if !rest.is_empty() && !rest.starts_with('#') {
        return None;
    }
    Some((close, (rest_end + 1).min(source.len())))
}
