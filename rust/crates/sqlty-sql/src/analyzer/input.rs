use std::borrow::Cow;

use super::dialect::SqlDialect;
use super::flavors::{flavored, Tokens};
use super::respell::{respell, respell_words};
use super::tokens::{apply, has_pair, tokens, Edit, Kind, Token};

pub(super) const PSYCOPG: [&str; 2] = ["$00", "?00"];

pub(super) const BOUND: [&str; 2] = ["$0", "?0"];

fn marker_end(sql: &str) -> usize {
    let query = sql
        .trim_start()
        .strip_prefix("--sql")
        .map(|marked| marked.split_once('\n').map_or("", |(_, query)| query));
    sql.len() - query.unwrap_or(sql).len()
}

pub(super) fn parser_input(sql: &str, dialect: SqlDialect) -> Input<'_> {
    let marker = marker_end(sql);
    let sql = &sql[marker..];
    let tokens = tokens(sql, dialect);
    let mut edits = Vec::new();
    let mut respelling = Vec::new();
    fixes(sql, &tokens, dialect, &mut edits);
    let rejected = flavored(
        &Tokens {
            sql,
            tokens: &tokens,
        },
        dialect,
        match dialect {
            SqlDialect::MARIADB => &mut respelling,
            _ => &mut edits,
        },
    );
    placeholders(sql, &tokens, dialect, &mut edits);
    in_lists(sql, &tokens, &mut edits);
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

fn may_spell_iso_types(sql: &str) -> bool {
    let object = |first, second| (first | 0x20 == b'b') & (second | 0x20 == b'j');
    let multiset = |first, second| (first | 0x20 == b'm') & (second | 0x20 == b'u');
    has_pair(sql, |first, second| {
        object(first, second) | multiset(first, second)
    })
}

pub(crate) fn iso_types(sql: &str, dialect: SqlDialect) -> Cow<'_, str> {
    if dialect != SqlDialect::Sqlite && !may_spell_iso_types(sql) {
        return Cow::Borrowed(sql);
    }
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
    let iso_types = may_spell_iso_types(sql);
    let mut skipped = 0;
    let mut on_conflict = false;
    for i in 0..tokens.len() {
        if i < skipped {
            continue;
        }
        if iso_types {
            iso_type(sql, tokens, i, edits);
        }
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
    let next = format!(" FOR {} OF", text(mode));
    let mut last = name_end(mode + 2);
    while let Some(comma) = last
        .and_then(|last| tokens.get(last + 1))
        .filter(|token| token.kind == Kind::Comma)
    {
        edits.push((comma.start, comma.end, next.clone()));
        last = last.and_then(|last| name_end(last + 2));
    }
}

struct ValueAfterIn {
    start: usize,
    end: usize,
    keyword: (usize, usize),
    negated: bool,
}

fn values_after_in(sql: &str, tokens: &[Token]) -> Vec<ValueAfterIn> {
    let text = |t: &Token| sql.get(t.start..t.end).unwrap_or_default();
    let named = |token: Option<&Token>, name: &str| {
        token.is_some_and(|t| t.kind == Kind::Word && text(t).eq_ignore_ascii_case(name))
    };
    let mut positions = Vec::new();
    let mut found = Vec::new();
    let mut last = [None, None];
    for (i, token) in tokens.iter().enumerate() {
        let [before, previous] = last;
        last = [previous, Some(token)];
        match token.kind {
            Kind::Open => positions.push(named(previous, "POSITION")),
            Kind::Close => {
                positions.pop();
            }
            _ => {}
        }
        let (Some(keyword), Some(name)) = (previous, tokens.get(i + 1)) else {
            continue;
        };
        let bound = matches!(text(token), "$" | "?" | ":")
            && name.kind == Kind::Word
            && name.start == token.end;
        if !bound || !named(previous, "IN") || positions.last() == Some(&true) {
            continue;
        }
        let not = before.filter(|_| named(before, "NOT"));
        found.push(ValueAfterIn {
            start: token.start,
            end: name.end,
            keyword: (not.unwrap_or(keyword).start, keyword.end),
            negated: not.is_some(),
        });
    }
    found
}

/// The byte offset of each placeholder of `sql` right after `IN` with only whitespace
/// between, and whether that is `NOT IN`; not the `IN` of `position(... IN ...)`, nor one in a
/// comment or a string.
pub fn placeholders_after_in(sql: &str, dialect: SqlDialect) -> Vec<(usize, bool)> {
    let gap = |value: &ValueAfterIn| sql.get(value.keyword.1..value.start).unwrap_or_default();
    values_after_in(sql, &tokens(sql, dialect))
        .iter()
        .filter(|value| gap(value).bytes().all(|b| b.is_ascii_whitespace()))
        .map(|value| (value.start, value.negated))
        .collect()
}

/// Per `?` of `sql`, in order, whether several values may take its place: it is an item in
/// parentheses, but for those of `ANY`, `ALL` and `SOME`, or in brackets, with a `::` cast or not.
pub fn expandable_placeholders(sql: &str, dialect: SqlDialect) -> Vec<bool> {
    let tokens = tokens(sql, dialect);
    let text = |i: usize| {
        tokens
            .get(i)
            .and_then(|t| sql.get(t.start..t.end))
            .unwrap_or_default()
    };
    let one_value = |word: &str| {
        ["ANY", "ALL", "SOME"]
            .iter()
            .any(|name| word.eq_ignore_ascii_case(name))
    };
    let mut open = Vec::new();
    let mut found = Vec::new();
    for i in 0..tokens.len() {
        match text(i) {
            "(" | "[" => open.push(i),
            ")" | "]" => {
                open.pop();
            }
            "?" => {
                let before = i.checked_sub(1).map_or("", text);
                let item = matches!(before, "(" | "[" | ",")
                    && matches!(
                        (text(i + 1), text(i + 2)),
                        (")" | "]" | ",", _) | (":", ":")
                    );
                let opener = open.last().copied().unwrap_or_default();
                let one = text(opener) == "("
                    && opener.checked_sub(1).is_some_and(|i| one_value(text(i)));
                found.push(item && !open.is_empty() && !one);
            }
            _ => {}
        }
    }
    found
}

/// Whether a `?` of `sql` is in a row of a `VALUES` that is not an `INSERT`'s own: once several
/// values take its place, that `VALUES` has more columns than `sql` shows.
pub fn values_of_unknown_width(sql: &str, dialect: SqlDialect) -> bool {
    let tokens = tokens(sql, dialect);
    let words = || {
        tokens
            .iter()
            .map(|t| sql.get(t.start..t.end).unwrap_or_default())
    };
    let is = |word: &str, name: &str| word.eq_ignore_ascii_case(name);
    let own = usize::from(words().any(|word| is(word, "INSERT")));
    let mut groups = vec![false];
    let mut rows = Vec::new();
    for word in words() {
        let listing = groups.last().copied().unwrap_or_default();
        match word {
            "(" => {
                rows.push(listing);
                groups.push(false);
            }
            ")" if rows.pop().is_some() => {
                groups.pop();
            }
            "?" if rows.last() == Some(&true) && rows.len() > own => return true,
            "," => {}
            _ => {
                groups.pop();
                groups.push(is(word, "VALUES"));
            }
        }
    }
    false
}

fn in_lists(sql: &str, tokens: &[Token], edits: &mut Vec<Edit>) {
    for value in values_after_in(sql, tokens) {
        let any = match value.negated {
            true => "<> ALL(",
            false => "= ANY(",
        };
        edits.push((value.keyword.0, value.keyword.1, any.to_string()));
        edits.push((value.end, value.end, ")".to_string()));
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
