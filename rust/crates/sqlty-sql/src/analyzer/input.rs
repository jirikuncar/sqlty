use std::borrow::Cow;
use std::sync::LazyLock;

use regex::Regex;

use super::dialect::SqlDialect;
use super::respell::{respell, respell_words};
use super::tokens::{apply, arguments, closing, tokens, Edit, Kind, Token};

static SQL_MARKER: LazyLock<Regex> = LazyLock::new(|| crate::regex(r"\A\s*--sql[^\n]*\n?"));

pub(super) const PSYCOPG: [&str; 2] = ["$00", "?00"];

pub(super) const BOUND: [&str; 2] = ["$0", "?0"];

pub(super) fn parser_input(sql: &str, dialect: SqlDialect) -> Input<'_> {
    let marker = SQL_MARKER.find(sql).map_or(0, |marker| marker.end());
    let sql = &sql[marker..];
    let tokens = tokens(sql, dialect);
    let mut edits = Vec::new();
    fixes(sql, &tokens, dialect, &mut edits);
    let rejected = (dialect == SqlDialect::COCKROACHDB)
        .then(|| cockroachdb(sql, &tokens, &mut edits))
        .flatten();
    placeholders(sql, &tokens, dialect, &mut edits);
    in_lists(sql, &tokens, &mut edits);
    let mut respelling = Vec::new();
    respell(sql, &tokens, dialect, &mut respelling);
    let respelled = (!respelling.is_empty()).then(|| {
        respelling.extend(edits.iter().cloned());
        respelling
    });
    let parsed = respelled.as_ref().unwrap_or(&edits);
    let mut moves: Vec<_> = parsed
        .iter()
        .map(|(start, end, text)| (*start, *end, text.len()))
        .collect();
    moves.sort_unstable();
    let mut last = 0;
    moves.retain(|&(start, end, _)| {
        let kept = start >= last;
        if kept {
            last = end;
        }
        kept
    });
    Input {
        respelled: respelled.map(|respelling| apply(sql, respelling).into_owned()),
        source: apply(sql, edits),
        marker,
        moves,
        rejected,
    }
}

pub(super) fn respelled_words(sql: &str, dialect: SqlDialect) -> Option<String> {
    let mut edits = Vec::new();
    respell_words(sql, &tokens(sql, dialect), dialect, &mut edits);
    (!edits.is_empty()).then(|| apply(sql, edits).into_owned())
}

pub(super) struct Input<'a> {
    pub(super) source: Cow<'a, str>,
    respelled: Option<String>,
    marker: usize,
    moves: Vec<(usize, usize, usize)>,
    pub(super) rejected: Option<&'static str>,
}

impl Input<'_> {
    pub(super) fn text(&self) -> &str {
        self.respelled.as_deref().unwrap_or(&self.source)
    }

    pub(super) fn original(&self, offset: usize, end: bool) -> usize {
        let mut shift = 0isize;
        for &(start, stop, len) in &self.moves {
            let at = start.saturating_add_signed(shift);
            if offset < at || (end && offset == at) {
                break;
            }
            if offset < at + len || (end && offset == at + len) {
                return self.marker + if end { stop } else { start };
            }
            shift += len as isize - (stop - start) as isize;
        }
        self.marker + offset.saturating_add_signed(-shift)
    }

    pub(super) fn originals(&self, sorted: &[usize]) -> Vec<usize> {
        let mut moves = self.moves.iter().peekable();
        let mut shift = 0isize;
        sorted
            .iter()
            .map(|&offset| {
                while let Some(&&(start, stop, len)) = moves.peek() {
                    let at = start.saturating_add_signed(shift);
                    if offset < at {
                        break;
                    }
                    if offset < at + len {
                        return self.marker + start;
                    }
                    shift += len as isize - (stop - start) as isize;
                    moves.next();
                }
                self.marker + offset.saturating_add_signed(-shift)
            })
            .collect()
    }

    pub(super) fn into_owned(self) -> Input<'static> {
        Input {
            source: Cow::Owned(self.source.into_owned()),
            respelled: self.respelled,
            marker: self.marker,
            moves: self.moves,
            rejected: self.rejected,
        }
    }
}

pub(crate) fn iso_types(sql: &str, dialect: SqlDialect) -> Cow<'_, str> {
    let tokens = tokens(sql, dialect);
    let mut edits = Vec::new();
    for i in 0..tokens.len() {
        iso_type(sql, &tokens, i, &mut edits);
        if dialect == SqlDialect::Sqlite {
            sqlite_array(sql, &tokens, i, &mut edits);
        }
    }
    apply(sql, edits)
}

fn sqlite_array(sql: &str, tokens: &[Token], i: usize, edits: &mut Vec<Edit>) {
    let text = |j: usize| tokens.get(j).map_or("", |t| &sql[t.start..t.end]);
    let token = &tokens[i];
    if token.kind != Kind::Word {
        return;
    }
    let word = text(i);
    let declares = i == 0
        || (is_name(text(i - 1))
            && i >= 2
            && matches!(tokens[i - 2].kind, Kind::Open | Kind::Comma));
    if text(i + 1) == "[" && text(i + 2) == "]" && tokens[i + 1].start == token.end {
        edits.push((token.end, tokens[i + 2].end, " ARRAY".to_string()));
    } else if declares {
        edits.extend(declared_array(token, word));
    }
}

fn declared_array(token: &Token, word: &str) -> Option<Edit> {
    if word.eq_ignore_ascii_case("ARRAY") {
        return Some((token.start, token.start, "ANY ".to_string()));
    }
    word.get(..6)
        .filter(|prefix| prefix.eq_ignore_ascii_case("ARRAY_"))
        .and(word.get(6..))
        .filter(|element| !element.is_empty())
        .map(|element| (token.start, token.end, format!("{element} ARRAY")))
}

fn fixes(sql: &str, tokens: &[Token], dialect: SqlDialect, edits: &mut Vec<Edit>) {
    let text = |i: usize| tokens.get(i).map_or("", |t| &sql[t.start..t.end]);
    let word = |i: usize, name: &str| {
        tokens.get(i).is_some_and(|t| t.kind == Kind::Word) && text(i).eq_ignore_ascii_case(name)
    };
    let mut skipped = 0;
    let mut on_conflict = false;
    for i in 0..tokens.len() {
        if i < skipped {
            continue;
        }
        iso_type(sql, tokens, i, edits);
        on_conflict |= word(i, "ON") && word(i + 1, "CONFLICT");
        if matches!(dialect, SqlDialect::Postgres(_))
            && on_conflict
            && word(i, "DO")
            && word(i + 1, "SELECT")
        {
            skipped = do_select(sql, tokens, i + 1, edits);
            continue;
        }
        if matches!(dialect, SqlDialect::Postgres(_)) && word(i, "FOR") {
            row_lock(sql, tokens, i, edits);
        }
        if dialect == SqlDialect::MARIADB && word(i + 1, "VALUE") && word(i + 2, "FOR") {
            sequence_value(sql, tokens, i, edits);
        }
        if dialect == SqlDialect::MARIADB && word(i, "COLUMN_GET") {
            column_get(sql, tokens, i, edits);
        }
        let set_operator = |j: usize| {
            ["UNION", "INTERSECT", "EXCEPT"]
                .iter()
                .any(|op| word(j, op))
        };
        if matches!(dialect, SqlDialect::Postgres(_) | SqlDialect::MySql(_))
            && word(i, "TABLE")
            && is_name(text(i + 1))
            && (i == 0
                || matches!(tokens[i - 1].kind, Kind::Open | Kind::Close)
                || set_operator(i - 1)
                || ((word(i - 1, "ALL") || word(i - 1, "DISTINCT"))
                    && set_operator(i.wrapping_sub(2))))
        {
            edits.push((tokens[i].start, tokens[i].end, "SELECT * FROM".to_string()));
        }
    }
}

fn sequence_value(sql: &str, tokens: &[Token], i: usize, edits: &mut Vec<Edit>) {
    let function = match sql[tokens[i].start..tokens[i].end]
        .to_ascii_uppercase()
        .as_str()
    {
        "NEXT" => "NEXTVAL(",
        "PREVIOUS" => "LASTVAL(",
        _ => return,
    };
    let named = |j: usize| {
        tokens
            .get(j)
            .is_some_and(|t| t.kind == Kind::Word || sql[t.start..].starts_with(['`', '"']))
    };
    let dot = |j: usize| tokens.get(j).is_some_and(|t| &sql[t.start..t.end] == ".");
    let mut last = i + 3;
    if !named(last) {
        return;
    }
    while dot(last + 1) && named(last + 2) {
        last += 2;
    }
    edits.push((tokens[i].start, tokens[i + 2].end, function.to_string()));
    edits.push((tokens[last].end, tokens[last].end, ")".to_string()));
}

fn column_get(sql: &str, tokens: &[Token], i: usize, edits: &mut Vec<Edit>) {
    let typed = arguments(tokens, i + 1).into_iter().find(|&j| {
        tokens[j].kind == Kind::Word
            && sql[tokens[j].start..tokens[j].end].eq_ignore_ascii_case("AS")
    });
    if let Some(at) = typed {
        edits.push((tokens[i].start, tokens[i].start, "CAST(".to_string()));
        edits.push((tokens[at].start, tokens[at].start, ") ".to_string()));
    }
}

fn cockroachdb(sql: &str, tokens: &[Token], edits: &mut Vec<Edit>) -> Option<&'static str> {
    let word = |i: usize, name: &str| {
        tokens
            .get(i)
            .is_some_and(|t| t.kind == Kind::Word && sql[t.start..t.end].eq_ignore_ascii_case(name))
    };
    let mut depth = 0usize;
    let combined = tokens.iter().enumerate().any(|(i, token)| {
        match token.kind {
            Kind::Open => depth += 1,
            Kind::Close => depth = depth.saturating_sub(1),
            _ => {}
        }
        depth == 0
            && ["UNION", "INTERSECT", "EXCEPT"]
                .iter()
                .any(|op| word(i, op))
    });
    depth = 0;
    let mut rejected = None;
    for (i, token) in tokens.iter().enumerate() {
        match token.kind {
            Kind::Open => depth += 1,
            Kind::Close => depth = depth.saturating_sub(1),
            _ => {}
        }
        if word(i, "UPSERT") && word(i + 1, "INTO") {
            upsert(sql, tokens, i, edits);
        }
        if word(i, "AS") && word(i + 1, "OF") && word(i + 2, "SYSTEM") && word(i + 3, "TIME") {
            let last = until(sql, tokens, i + 4, |j| {
                tokens[j].kind == Kind::Comma
                    || AFTER_SYSTEM_TIME.iter().any(|keyword| word(j, keyword))
            });
            let end = tokens.get(last).map_or(sql.len(), |t| t.start);
            edits.push((token.start, end, String::new()));
            if depth > 0 || combined {
                rejected =
                    Some("CockroachDB takes `AS OF SYSTEM TIME` only on a top-level statement");
            }
        }
    }
    rejected
}

const AFTER_SYSTEM_TIME: [&str; 20] = [
    "WHERE",
    "GROUP",
    "HAVING",
    "WINDOW",
    "ORDER",
    "LIMIT",
    "OFFSET",
    "FETCH",
    "FOR",
    "UNION",
    "INTERSECT",
    "EXCEPT",
    "JOIN",
    "INNER",
    "LEFT",
    "RIGHT",
    "FULL",
    "CROSS",
    "NATURAL",
    "RETURNING",
];

fn until(sql: &str, tokens: &[Token], from: usize, stop: impl Fn(usize) -> bool) -> usize {
    let mut depth = 0usize;
    (from..tokens.len())
        .find(|&j| {
            let at_top = depth == 0;
            match tokens[j].kind {
                Kind::Open => depth += 1,
                Kind::Close if at_top => return true,
                Kind::Close => depth -= 1,
                _ => {}
            }
            at_top && (&sql[tokens[j].start..tokens[j].end] == ";" || stop(j))
        })
        .unwrap_or(tokens.len())
}

fn upsert(sql: &str, tokens: &[Token], i: usize, edits: &mut Vec<Edit>) {
    let text = |j: usize| tokens.get(j).map_or("", |t| &sql[t.start..t.end]);
    edits.push((tokens[i].start, tokens[i].end, "INSERT".to_string()));
    let mut open = i + 3;
    while text(open) == "." {
        open += 2;
    }
    if text(open).eq_ignore_ascii_case("AS") {
        open += 2;
    }
    let Some(close) = tokens
        .get(open)
        .filter(|t| t.kind == Kind::Open)
        .and_then(|_| closing(tokens, open))
    else {
        return;
    };
    let columns: Vec<&str> = arguments(tokens, open)
        .into_iter()
        .filter(|&j| tokens[j].kind == Kind::Word)
        .map(text)
        .collect();
    let end = until(sql, tokens, close + 1, |j| {
        text(j).eq_ignore_ascii_case("RETURNING")
    });
    let returning = text(end).eq_ignore_ascii_case("RETURNING");
    let at = match returning {
        true => tokens[end].start,
        false => tokens[end - 1].end,
    };
    let set: Vec<String> = columns
        .iter()
        .map(|c| format!("{c} = excluded.{c}"))
        .collect();
    let space = if returning { " " } else { "" };
    edits.push((
        at,
        at,
        format!(" ON CONFLICT DO UPDATE SET {}{space}", set.join(", ")),
    ));
}

pub(super) const DO_SELECT: &str = "sqlty do select";

fn do_select(sql: &str, tokens: &[Token], select: usize, edits: &mut Vec<Edit>) -> usize {
    let lock = [
        &["FOR", "UPDATE"][..],
        &["FOR", "NO", "KEY", "UPDATE"],
        &["FOR", "SHARE"],
        &["FOR", "KEY", "SHARE"],
    ]
    .into_iter()
    .find(|words| {
        words.iter().enumerate().all(|(k, name)| {
            tokens.get(select + 1 + k).is_some_and(|t| {
                t.kind == Kind::Word && sql[t.start..t.end].eq_ignore_ascii_case(name)
            })
        })
    })
    .map_or(0, <[&str]>::len);
    let last = select + lock;
    edits.push((
        tokens[select].start,
        tokens[last].end,
        format!("UPDATE SET \"{DO_SELECT}\" = DEFAULT"),
    ));
    last + 1
}

fn iso_type(sql: &str, tokens: &[Token], i: usize, edits: &mut Vec<Edit>) {
    let word = |j: usize, name: &str| {
        tokens
            .get(j)
            .is_some_and(|t| t.kind == Kind::Word && sql[t.start..t.end].eq_ignore_ascii_case(name))
    };
    if word(i, "BINARY") && word(i + 1, "LARGE") && word(i + 2, "OBJECT") {
        edits.push((tokens[i].start, tokens[i + 2].end, "BLOB".to_string()));
    } else if word(i, "MULTISET") && i > 0 && spaced(sql, &tokens[i - 1], &tokens[i]) {
        edits.push((tokens[i - 1].end, tokens[i].end, "[]".to_string()));
    }
}

fn spaced(sql: &str, before: &Token, after: &Token) -> bool {
    let gap = &sql[before.end..after.start];
    !gap.is_empty() && gap.bytes().all(|b| b.is_ascii_whitespace())
}

fn is_name(text: &str) -> bool {
    text.starts_with(['"', '`'])
        || text
            .bytes()
            .next()
            .is_some_and(|b| b == b'_' || b.is_ascii_alphanumeric())
}

fn row_lock(sql: &str, tokens: &[Token], i: usize, edits: &mut Vec<Edit>) {
    let text = |j: usize| tokens.get(j).map_or("", |t| &sql[t.start..t.end]);
    let word = |j: usize, name: &str| {
        tokens.get(j).is_some_and(|t| t.kind == Kind::Word) && text(j).eq_ignore_ascii_case(name)
    };
    const MODES: [&[&str]; 4] = [
        &["NO", "KEY", "UPDATE"],
        &["KEY", "SHARE"],
        &["UPDATE"],
        &["SHARE"],
    ];
    let Some(words) = MODES.iter().find(|words| {
        words
            .iter()
            .enumerate()
            .all(|(k, name)| word(i + 1 + k, name))
    }) else {
        return;
    };
    let mode = i + words.len();
    if words.len() > 1 {
        edits.push((tokens[i + 1].start, tokens[mode].start, String::new()));
    }
    if !word(mode + 1, "OF") {
        return;
    }
    let name_end = |mut j: usize| {
        if !is_name(text(j)) {
            return None;
        }
        while text(j + 1) == "." && is_name(text(j + 2)) {
            j += 2;
        }
        Some(j)
    };
    let Some(first) = name_end(mode + 2) else {
        return;
    };
    let mut last = first;
    while tokens.get(last + 1).is_some_and(|t| t.kind == Kind::Comma) {
        match name_end(last + 2) {
            Some(end) => last = end,
            None => break,
        }
    }
    if last > first {
        edits.push((tokens[first].end, tokens[last].end, String::new()));
    }
}

fn in_lists(sql: &str, tokens: &[Token], edits: &mut Vec<Edit>) {
    let word = |j: usize, name: &str| {
        tokens.get(j).is_some_and(|t| t.kind == Kind::Word)
            && sql[tokens[j].start..tokens[j].end].eq_ignore_ascii_case(name)
    };
    for (i, sigil) in tokens.iter().enumerate().skip(1) {
        let placeholder = matches!(&sql[sigil.start..sigil.end], "$" | "?" | ":")
            && word(i - 1, "IN")
            && tokens
                .get(i + 1)
                .is_some_and(|name| name.kind == Kind::Word && name.start == sigil.end);
        if !placeholder {
            continue;
        }
        let negated = i >= 2 && word(i - 2, "NOT");
        let (start, any) = if negated {
            (tokens[i - 2].start, "<> ALL(")
        } else {
            (tokens[i - 1].start, "= ANY(")
        };
        edits.push((start, tokens[i - 1].end, any.to_string()));
        edits.push((tokens[i + 1].end, tokens[i + 1].end, ")".to_string()));
    }
}

fn placeholders(sql: &str, tokens: &[Token], dialect: SqlDialect, edits: &mut Vec<Edit>) {
    let placeholder = PSYCOPG[usize::from(!matches!(dialect, SqlDialect::Postgres(_)))];
    let bytes = sql.as_bytes();
    let mut quoted = tokens
        .iter()
        .filter(|t| t.kind == Kind::Other && t.end - t.start > 1)
        .peekable();
    let mut i = 0;
    while let Some(at) = sql[i..].find('%').map(|n| i + n) {
        while quoted.next_if(|t| t.end <= at).is_some() {}
        let in_literal = quoted.peek().is_some_and(|t| t.start < at);
        let rest = &bytes[at + 1..];
        let end = if rest.first() == Some(&b'%') {
            edits.push((at, at + 2, "%".to_string()));
            at + 2
        } else if in_literal {
            at + 1
        } else {
            let name = match rest.first() {
                Some(b'(') => sql[at + 2..].find(')').map_or(0, |n| n + 2),
                _ => 0,
            };
            match rest.get(name) {
                Some(b's' | b'b' | b't') if name != 2 => {
                    edits.push((at, at + name + 2, placeholder.to_string()));
                    at + name + 2
                }
                _ => at + 1,
            }
        };
        i = end;
    }
}
