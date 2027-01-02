use std::borrow::Cow;

use crate::{pattern, Pattern};

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Kind {
    Space,
    Comment,
    Quoted,
    Word,
    Punct,
}

pub(crate) type Piece<'a> = (Kind, &'a str);

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Class {
    Word,
    Dollar,
    Space,
    Punct,
    Opening,
}

static CLASSES: [Class; 256] = {
    let mut classes = [Class::Punct; 256];
    let mut slots: &mut [Class] = &mut classes;
    let mut byte = 0u8;
    while let [slot, rest @ ..] = slots {
        *slot = match byte {
            b' ' | b'\t' | b'\n' | b'\r' | b'\x0c' => Class::Space,
            b'a'..=b'z' | b'A'..=b'Z' | b'0'..=b'9' | b'_' | 0x80.. => Class::Word,
            b'/' | b'*' | b'-' | b'#' | b'\'' | b'"' | b'`' => Class::Opening,
            b'$' => Class::Dollar,
            _ => Class::Punct,
        };
        slots = rest;
        byte = byte.wrapping_add(1);
    }
    classes
};

pub(crate) fn class(byte: u8) -> Class {
    CLASSES[usize::from(byte)]
}

pub(crate) fn run_end(bytes: &[u8], from: usize, within: impl Fn(u8) -> bool) -> usize {
    from + bytes.iter().skip(from).take_while(|&&b| within(b)).count()
}

fn quoted_end(bytes: &[u8], start: usize, quote: u8, backslash: bool) -> usize {
    let mut i = start + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if backslash => i += 2,
            b if b == quote && bytes.get(i + 1) == Some(&quote) => i += 2,
            b if b == quote => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn dollar_end(sql: &str, start: usize) -> Option<usize> {
    let bytes = sql.as_bytes();
    let mut i = start + 1;
    while i < bytes.len()
        && (bytes[i].is_ascii_alphabetic()
            || bytes[i] == b'_'
            || (i > start + 1 && bytes[i].is_ascii_digit()))
    {
        i += 1;
    }
    if bytes.get(i) != Some(&b'$') {
        return None;
    }
    let tag = &sql[start..=i];
    Some(
        sql[i + 1..]
            .find(tag)
            .map_or(sql.len(), |at| i + 1 + at + tag.len()),
    )
}

fn line_end(bytes: &[u8], from: usize) -> usize {
    bytes[from..]
        .iter()
        .position(|&b| b == b'\n')
        .map_or(bytes.len(), |n| from + n)
}

pub(crate) fn block_comment_end(bytes: &[u8], from: usize) -> usize {
    let (mut depth, mut i) = (1, from + 2);
    while i < bytes.len() && depth > 0 {
        match bytes.get(i..i + 2) {
            Some(b"/*") => (depth, i) = (depth + 1, i + 2),
            Some(b"*/") => (depth, i) = (depth - 1, i + 2),
            _ => i += 1,
        }
    }
    i.min(bytes.len())
}

fn scan(sql: &str, mysql: bool) -> impl Iterator<Item = Piece<'_>> {
    let bytes = sql.as_bytes();
    let mut last: Option<Piece> = None;
    let mut i = 0;
    let mut executable = false;
    std::iter::from_fn(move || {
        let b = *bytes.get(i)?;
        let (kind, end) = match class(b) {
            Class::Word => {
                let within = |b| matches!(class(b), Class::Word | Class::Dollar);
                (Kind::Word, run_end(bytes, i, within))
            }
            Class::Dollar => match dollar_end(sql, i) {
                Some(end) => (Kind::Quoted, end),
                None => (Kind::Punct, i + 1),
            },
            Class::Space => {
                let within = |b| class(b) == Class::Space;
                (Kind::Space, run_end(bytes, i, within))
            }
            Class::Punct => (Kind::Punct, i + 1),
            Class::Opening => match b {
                b'/' if mysql && bytes[i..].starts_with(b"/*!") => {
                    executable = true;
                    let digits = |b: u8| b.is_ascii_digit();
                    (Kind::Comment, run_end(bytes, i + 3, digits))
                }
                b'*' if executable && bytes.get(i + 1) == Some(&b'/') => {
                    executable = false;
                    (Kind::Comment, i + 2)
                }
                b'-' if bytes.get(i + 1) == Some(&b'-') => (Kind::Comment, line_end(bytes, i)),
                b'#' if mysql => (Kind::Comment, line_end(bytes, i)),
                b'/' if bytes.get(i + 1) == Some(&b'*') => {
                    (Kind::Comment, block_comment_end(bytes, i))
                }
                b'\'' => {
                    let escaped = mysql
                        || matches!(last, Some((Kind::Word, w)) if w.eq_ignore_ascii_case("e"));
                    (Kind::Quoted, quoted_end(bytes, i, b'\'', escaped))
                }
                b'"' | b'`' => (Kind::Quoted, quoted_end(bytes, i, b, false)),
                _ => (Kind::Punct, i + 1),
            },
        };
        let end = end.min(bytes.len());
        let piece = (kind, &sql[i..end]);
        last = Some(piece);
        i = end;
        Some(piece)
    })
}

fn render(pieces: &[Piece]) -> String {
    pieces
        .iter()
        .map(|&(kind, text)| if kind == Kind::Comment { " " } else { text })
        .collect()
}

pub(crate) fn is_punct(piece: &Piece, ch: &str) -> bool {
    piece.0 == Kind::Punct && piece.1 == ch
}

pub(crate) fn is_word(piece: &Piece, word: &str) -> bool {
    piece.0 == Kind::Word && piece.1.eq_ignore_ascii_case(word)
}

fn significant(piece: &Piece) -> bool {
    !matches!(piece.0, Kind::Space | Kind::Comment)
}

fn significant_at(pieces: &[Piece]) -> Vec<usize> {
    let spots = pieces.iter().enumerate();
    spots
        .filter(|(_, piece)| significant(piece))
        .map(|(at, _)| at)
        .collect()
}

pub(crate) struct Statement<'a> {
    pieces: Vec<Piece<'a>>,
    text: &'a str,
}

pub(crate) struct CreatedFunction {
    pub name: Vec<String>,
    pub words: Vec<String>,
}

pub(crate) struct Routine {
    pub kind: &'static str,
    pub name: Vec<String>,
    pub parameters: Vec<Parameter>,
    pub body: String,
}

pub(crate) struct Parameter {
    pub name: Option<String>,
    pub type_name: String,
    pub input: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct RowTrigger {
    pub name: Vec<String>,
    pub table: Vec<String>,
    pub events: RowEvents,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct InsteadOf {
    pub name: Vec<String>,
    pub view: Vec<String>,
    pub events: ViewEvents,
    pub rule: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct ViewEvents {
    pub insert: bool,
    pub update: bool,
    pub delete: bool,
}

/// The statements a row trigger fires for.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RowEvents {
    pub insert: bool,
    pub update: bool,
}

const LIKE_COLUMN: &str = "sqlty_like_";

const MAX_ALTER_HEAD: usize = 256;

pub(crate) type Like = (String, Vec<String>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct NotNull {
    pub name: Option<String>,
    pub column: String,
    pub inherit: bool,
    pub valid: bool,
}

pub(crate) enum Part {
    Rest(String),
    NotNull(NotNull),
}

pub(crate) struct NotNulls {
    pub table: Vec<String>,
    pub parts: Vec<Part>,
}

impl<'a> Statement<'a> {
    pub(crate) fn pieces(&self) -> Vec<Piece<'a>> {
        self.pieces.iter().copied().filter(significant).collect()
    }
}

impl Statement<'_> {
    pub(crate) fn sql(&self) -> Cow<'_, str> {
        if self.pieces.iter().any(|piece| piece.0 == Kind::Comment) {
            return Cow::Owned(render(&self.pieces).trim().to_string());
        }
        Cow::Borrowed(self.text.trim())
    }

    pub(crate) fn size(&self) -> usize {
        self.text.len()
    }

    fn starts_with(&self, word: &str) -> bool {
        let mut significant = self.pieces.iter().filter(|p| significant(p));
        significant.next().is_some_and(|p| is_word(p, word))
    }

    pub(crate) fn created(&self) -> Option<&str> {
        const MODIFIERS: [&str; 8] = [
            "or",
            "unique",
            "replace",
            "temp",
            "temporary",
            "materialized",
            "recursive",
            "secure",
        ];
        let words: Vec<&Piece> = self.pieces.iter().filter(|p| significant(p)).collect();
        if !words.first().is_some_and(|p| is_word(p, "create")) {
            return None;
        }
        let mut at = 1;
        while let Some(word) = words.get(at) {
            let eq = words.get(at + 1).is_some_and(|p| is_punct(p, "="));
            let modifier = MODIFIERS.iter().any(|m| is_word(word, m));
            let assigned = eq && (is_word(word, "algorithm") || is_word(word, "definer"));
            let security =
                is_word(word, "sql") && words.get(at + 1).is_some_and(|p| is_word(p, "security"));
            if !modifier && !assigned && !security {
                return (word.0 == Kind::Word).then_some(word.1);
            }
            let host =
                is_word(word, "definer") && words.get(at + 3).is_some_and(|p| is_punct(p, "@"));
            at += match (modifier, assigned && host) {
                (true, _) => 1,
                (false, true) => 5,
                (false, false) => 3,
            };
        }
        None
    }

    pub(crate) fn without_check_option(&self) -> Option<String> {
        let sig: Vec<usize> = significant_at(&self.pieces);
        let words = |from: usize, expected: &[&str]| {
            sig.len() >= from + expected.len()
                && expected
                    .iter()
                    .zip(&sig[sig.len() - from - expected.len()..])
                    .all(|(w, &at)| is_word(&self.pieces[at], w))
        };
        let start = [
            &["with", "check", "option"][..],
            &["with", "cascaded", "check", "option"],
            &["with", "local", "check", "option"],
        ]
        .iter()
        .find(|clause| words(0, clause))
        .map(|clause| sig[sig.len() - clause.len()])?;
        Some(render(&self.pieces[..start]).trim_end().to_string())
    }

    pub(crate) fn domain(&self) -> Option<(String, String)> {
        const CLAUSES: [&str; 6] = ["collate", "default", "constraint", "check", "not", "null"];
        let pieces: Vec<&Piece> = self.pieces.iter().filter(|p| significant(p)).collect();
        let name_at = pieces.iter().position(|p| is_word(p, "domain"))? + 1;
        let name_len = pieces[name_at..]
            .iter()
            .enumerate()
            .take_while(|(at, p)| {
                if at % 2 == 0 {
                    matches!(p.0, Kind::Word | Kind::Quoted)
                } else {
                    is_punct(p, ".")
                }
            })
            .count();
        let type_at = name_at
            + name_len
            + usize::from(
                pieces
                    .get(name_at + name_len)
                    .is_some_and(|p| is_word(p, "as")),
            );
        let type_len = pieces[type_at..]
            .iter()
            .position(|p| p.0 == Kind::Word && CLAUSES.iter().any(|c| is_word(p, c)))
            .unwrap_or(pieces.len() - type_at);
        let text = |range: &[&Piece]| range.iter().map(|p| p.1).collect::<Vec<_>>().join(" ");
        (name_len > 0 && type_len > 0).then(|| {
            (
                pieces[name_at..name_at + name_len]
                    .iter()
                    .map(|p| p.1)
                    .collect(),
                text(&pieces[type_at..type_at + type_len]),
            )
        })
    }

    pub(crate) fn domain_not_null(&self) -> bool {
        let mut depth = 0usize;
        let pieces: Vec<&Piece> = self.pieces.iter().filter(|p| significant(p)).collect();
        pieces.windows(2).any(|pair| {
            if is_punct(pair[0], "(") {
                depth += 1;
            } else if is_punct(pair[0], ")") {
                depth = depth.saturating_sub(1);
            }
            depth == 0 && is_word(pair[0], "not") && is_word(pair[1], "null")
        })
    }

    pub(crate) fn domain_checks(&self) -> Vec<String> {
        let spots: Vec<usize> = significant_at(&self.pieces);
        let pieces: Vec<&Piece> = spots.iter().map(|&at| &self.pieces[at]).collect();
        let mut checks = Vec::new();
        let mut at = 0;
        while at + 1 < pieces.len() {
            if !(is_word(pieces[at], "check") && is_punct(pieces[at + 1], "(")) {
                at += 1;
                continue;
            }
            let mut depth = 0usize;
            let mut end = None;
            for (offset, piece) in pieces[at + 1..].iter().enumerate() {
                if is_punct(piece, "(") {
                    depth += 1;
                } else if is_punct(piece, ")") {
                    depth -= 1;
                    if depth == 0 {
                        end = Some(at + 1 + offset);
                        break;
                    }
                }
            }
            let Some(end) = end else { break };
            checks.push(render(&self.pieces[spots[at + 1] + 1..spots[end]]));
            at = end + 1;
        }
        checks
    }

    pub(crate) fn normalized(&self) -> String {
        let mut text = String::new();
        self.normalize_into(&mut text);
        text
    }

    pub(crate) fn normalize_into(&self, text: &mut String) {
        let word = |b: u8| b.is_ascii_alphanumeric() || b == b'_';
        text.clear();
        text.reserve(self.size() + self.pieces.len());
        for (_, token) in self.pieces.iter().filter(|p| significant(p)) {
            let start = text.len();
            text.push_str(token);
            if token.bytes().all(word) {
                text.get_mut(start..).map(str::make_ascii_lowercase);
            }
            text.push(' ');
        }
    }

    pub(crate) fn tokens(&self) -> Vec<&str> {
        let mut tokens = Vec::with_capacity(self.pieces.len());
        tokens.extend(self.pieces.iter().filter(|p| significant(p)).map(|p| p.1));
        tokens
    }

    pub(crate) fn range_in(&self, sql: &str) -> Option<std::ops::Range<usize>> {
        let at = |piece: &Piece| piece.1.as_ptr() as usize - sql.as_ptr() as usize;
        let first = self.pieces.iter().find(|p| significant(p))?;
        let last = self.pieces.iter().rfind(|p| significant(p))?;
        Some(at(first)..at(last) + last.1.len())
    }

    pub(crate) fn column_definitions<'s>(
        &self,
        sql: &'s str,
    ) -> Vec<(String, Vec<(usize, &'s str)>)> {
        let at = |piece: &Piece| piece.1.as_ptr() as usize - sql.as_ptr() as usize;
        let sig: Vec<(usize, Kind, &'s str)> = self
            .pieces
            .iter()
            .filter(|p| significant(p))
            .map(|p| {
                let start = at(p);
                (start, p.0, &sql[start..start + p.1.len()])
            })
            .collect();
        let word = |i: usize, w: &str| {
            sig.get(i)
                .is_some_and(|(_, kind, text)| *kind == Kind::Word && text.eq_ignore_ascii_case(w))
        };
        let groups = |from: usize, to: usize| {
            let mut groups = Vec::new();
            let (mut depth, mut start) = (0usize, from);
            for (i, (_, _, text)) in sig.iter().enumerate().take(to).skip(from) {
                match *text {
                    "(" | "[" => depth += 1,
                    ")" | "]" => depth = depth.saturating_sub(1),
                    "," if depth == 0 => {
                        groups.push(start..i);
                        start = i + 1;
                    }
                    _ => {}
                }
            }
            groups.push(start..to);
            groups
        };
        let definitions: Vec<std::ops::Range<usize>> = if word(0, "create") {
            let open = sig.iter().take_while(|(_, _, text)| *text != "(").count();
            let mut depth = 0usize;
            let close = (open..sig.len())
                .find(|&i| {
                    match sig[i].2 {
                        "(" => depth += 1,
                        ")" => depth = depth.saturating_sub(1),
                        _ => {}
                    }
                    depth == 0
                })
                .unwrap_or(sig.len());
            groups(open + 1, close)
        } else {
            groups(0, sig.len())
                .into_iter()
                .filter_map(|group| {
                    let add = group.clone().find(|&i| word(i, "add"))?;
                    let mut start = add + 1;
                    if word(start, "column") {
                        start += 1;
                    }
                    if word(start, "if") && word(start + 1, "not") && word(start + 2, "exists") {
                        start += 3;
                    }
                    Some(start..group.end)
                })
                .collect()
        };
        definitions
            .into_iter()
            .filter_map(|range| {
                let (_, kind, name) = sig.get(range.start).filter(|_| range.start < range.end)?;
                let name = match kind {
                    Kind::Word => name.to_lowercase(),
                    _ => name.trim_matches('"').to_string(),
                };
                let tokens = sig[range.start + 1..range.end]
                    .iter()
                    .map(|(start, _, text)| (*start, *text))
                    .collect();
                Some((name, tokens))
            })
            .collect()
    }

    pub(crate) fn has_word(&self, word: &str) -> bool {
        self.pieces.iter().any(|p| is_word(p, word))
    }

    pub(crate) fn virtual_table(&self) -> Option<(String, String, Vec<Vec<String>>)> {
        let pieces = &self.pieces;
        let sig: Vec<usize> = significant_at(pieces);
        let word = |n: usize, w: &str| sig.get(n).is_some_and(|&at| is_word(&pieces[at], w));
        if !(word(0, "create") && word(1, "virtual") && word(2, "table")) {
            return None;
        }
        let first = if word(3, "if") { 6 } else { 3 };
        let using = (first..sig.len()).find(|&n| word(n, "using"))?;
        let name = render(&pieces[sig[first]..sig[using]]).trim().to_string();
        let module = pieces.get(*sig.get(using + 1)?)?.1.to_string();
        let Some(&open) = sig.get(using + 2).filter(|&&at| is_punct(&pieces[at], "(")) else {
            return Some((name, module, Vec::new()));
        };
        let close = matching_paren(pieces, open)?;
        let mut args = vec![Vec::new()];
        let mut at = open + 1;
        while at < close {
            let piece = &pieces[at];
            if is_punct(piece, ",") {
                args.push(Vec::new());
            } else if significant(piece) {
                let end = if is_punct(piece, "(") {
                    matching_paren(pieces, at)?
                } else {
                    at
                };
                args.last_mut()?.push(piece.1.to_string());
                at = end;
            }
            at += 1;
        }
        args.retain(|arg| !arg.is_empty());
        Some((name, module, args))
    }

    pub(crate) fn is_create_table(&self) -> bool {
        let mut sig = self.pieces.iter().filter(|p| significant(p));
        sig.next().is_some_and(|p| is_word(p, "create"))
            && sig
                .take_while(|p| p.0 == Kind::Word)
                .any(|p| is_word(p, "table"))
    }

    pub(crate) fn target(&self, verb: &str) -> Option<(String, Vec<String>)> {
        self.target_and_action(verb)
            .map(|(kind, name, _)| (kind, name))
    }

    pub(crate) fn target_and_action(
        &self,
        verb: &str,
    ) -> Option<(String, Vec<String>, Vec<String>)> {
        if !self.starts_with(verb) {
            return None;
        }
        let pieces: Vec<&Piece> = self.pieces.iter().filter(|p| significant(p)).collect();
        let mut at = 1;
        let mut kind = pieces.get(at)?.1.to_lowercase();
        at += 1;
        if kind == "materialized" {
            kind = pieces.get(at)?.1.to_lowercase();
            at += 1;
        }
        for skip in [&["if", "exists"][..], &["only"][..]] {
            if skip
                .iter()
                .enumerate()
                .all(|(i, w)| pieces.get(at + i).is_some_and(|p| is_word(p, w)))
            {
                at += skip.len();
            }
        }
        let (name, used) = name_parts(&pieces[at..]);
        let action = pieces[at + used..]
            .iter()
            .map_while(|p| (p.0 == Kind::Word).then(|| p.1.to_lowercase()))
            .take(2)
            .collect();
        (!name.is_empty()).then_some((kind, name, action))
    }

    pub(crate) fn before_row_trigger(&self) -> Option<RowTrigger> {
        if !self.has_word("trigger") {
            return None;
        }
        let pieces: Vec<&Piece> = self.pieces.iter().filter(|p| significant(p)).collect();
        let mut at = pieces.iter().position(|p| is_word(p, "trigger"))? + 1;
        if !pieces[..at].iter().any(|p| is_word(p, "create")) {
            return None;
        }
        if pieces
            .get(at..at + 3)
            .is_some_and(|w| is_word(w[0], "if") && is_word(w[1], "not") && is_word(w[2], "exists"))
        {
            at += 3;
        }
        let (name, used) = name_parts(&pieces[at..]);
        at += used;
        if !pieces.get(at).is_some_and(|p| is_word(p, "before")) {
            return None;
        }
        let on = at + pieces[at..].iter().position(|p| is_word(p, "on"))?;
        let for_each_row = pieces[on..]
            .windows(3)
            .any(|w| is_word(w[0], "for") && is_word(w[1], "each") && is_word(w[2], "row"));
        let fires_on = |event| pieces[at..on].iter().any(|p| is_word(p, event));
        let events = RowEvents {
            insert: fires_on("insert"),
            update: fires_on("update"),
        };
        let table = name_parts(&pieces[on + 1..]).0;
        (for_each_row && (events.insert || events.update) && !table.is_empty()).then_some(
            RowTrigger {
                name,
                table,
                events,
            },
        )
    }

    pub(crate) fn instead_of(&self) -> Option<InsteadOf> {
        let pieces: Vec<&Piece> = self.pieces.iter().filter(|p| significant(p)).collect();
        let word = |at: usize, w: &str| pieces.get(at).is_some_and(|p| is_word(p, w));
        if !word(0, "create") {
            return None;
        }
        let mut at = 1;
        while ["or", "replace", "temp", "temporary"]
            .iter()
            .any(|w| word(at, w))
        {
            at += 1;
        }
        let rule = word(at, "rule");
        if !rule && !word(at, "trigger") {
            return None;
        }
        at += 1;
        if word(at, "if") && word(at + 1, "not") && word(at + 2, "exists") {
            at += 3;
        }
        let (name, used) = name_parts(&pieces[at..]);
        at += used;
        if !rule && !(word(at, "instead") && word(at + 1, "of")) {
            return None;
        }
        let on = at + pieces[at..].iter().position(|p| is_word(p, "on"))?;
        let fires_on = |event| pieces[at..on].iter().any(|p| is_word(p, event));
        let mut events = ViewEvents {
            insert: fires_on("insert"),
            update: fires_on("update"),
            delete: fires_on("delete"),
        };
        let target = if rule {
            let (event, to) = (pieces.get(on + 1)?, on + 2);
            events = ViewEvents {
                insert: is_word(event, "insert"),
                update: is_word(event, "update"),
                delete: is_word(event, "delete"),
            };
            let (table, used) = name_parts(&pieces[(to + 1).min(pieces.len())..]);
            let body = to + 1 + used;
            let unconditional = word(to, "to") && word(body, "do") && word(body + 1, "instead");
            if !unconditional {
                return None;
            }
            table
        } else {
            name_parts(&pieces[on + 1..]).0
        };
        (!target.is_empty()).then_some(InsteadOf {
            name,
            view: target,
            events,
            rule,
        })
    }

    pub(crate) fn created_function(&self) -> Option<CreatedFunction> {
        let mut sig = self.pieces.iter().filter(|p| significant(p));
        let [first, second, third, fourth] = [sig.next(), sig.next(), sig.next(), sig.next()];
        let word = |found: Option<&Piece>, w: &str| found.is_some_and(|p| is_word(p, w));
        let replace = word(second, "or") && word(third, "replace") && word(fourth, "function");
        let mut at = match (word(first, "create"), replace, word(second, "function")) {
            (true, true, _) => 4,
            (true, false, true) => 2,
            _ => return None,
        };
        let pieces: Vec<&Piece> = self.pieces.iter().filter(|p| significant(p)).collect();
        let (name, used) = name_parts(pieces.get(at..).unwrap_or_default());
        at += used;
        let mut depth = 0usize;
        let mut words = Vec::new();
        for piece in pieces.iter().skip(at) {
            match piece.1 {
                "(" => depth += 1,
                ")" => depth = depth.saturating_sub(1),
                _ if depth == 0
                    && (piece.0 == Kind::Word || words.last().is_some_and(|w| w == "language")) =>
                {
                    let word = unquote(piece.1).to_lowercase();
                    let body = matches!(word.as_str(), "return" | "begin");
                    words.push(word);
                    if body {
                        break;
                    }
                }
                _ => {}
            }
        }
        Some(CreatedFunction { name, words })
    }

    pub(crate) fn plpgsql_routine(&self) -> Option<Routine> {
        let first = self.pieces.iter().find(|p| significant(p))?;
        if !is_word(first, "create") {
            return None;
        }
        let pieces = self.pieces();
        let refs: Vec<&Piece> = pieces.iter().collect();
        let word = |at: usize, w: &str| pieces.get(at).is_some_and(|p| is_word(p, w));
        let at = if word(1, "or") && word(2, "replace") {
            3
        } else {
            1
        };
        let kind = ["function", "procedure"]
            .into_iter()
            .find(|kind| word(at, kind))?;
        let (name, used) = name_parts(refs.get(at + 1..)?);
        let open = at + 1 + used;
        pieces.get(open).filter(|p| is_punct(p, "("))?;
        let close = matching_paren(&pieces, open)?;
        let options = pieces.get(close + 1..)?;
        let after = |key: &str| {
            let at = top_level(options, |p| is_word(p, key))?;
            options.get(at + 1)
        };
        if unquote(after("language")?.1).to_lowercase() != "plpgsql" {
            return None;
        }
        let body = after("as").filter(|body| body.0 == Kind::Quoted)?;
        let parameters = split_top_level(pieces.get(open + 1..close)?, ",");
        Some(Routine {
            kind,
            name,
            parameters: parameters.into_iter().map(parameter).collect(),
            body: string_text(body.1),
        })
    }

    pub(crate) fn without_inherited_star(&self) -> Option<String> {
        let sig: Vec<usize> = significant_at(&self.pieces);
        let word = |i: usize, w: &str| sig.get(i).is_some_and(|&at| is_word(&self.pieces[at], w));
        if !word(0, "alter") || !word(1, "table") {
            return None;
        }
        let mut at = 2;
        if word(at, "if") && word(at + 1, "exists") {
            at += 2;
        }
        let names: Vec<&Piece> = sig[at..].iter().map(|&i| &self.pieces[i]).collect();
        let star = sig[at + name_parts(&names).1..].first().copied()?;
        is_punct(&self.pieces[star], "*")
            .then(|| render(&self.pieces[..star]) + &render(&self.pieces[star + 1..]))
    }

    pub(crate) fn name_parts_after(&self, keyword: &str) -> Vec<String> {
        let pieces: Vec<&Piece> = self.pieces.iter().filter(|p| significant(p)).collect();
        let Some(at) = pieces.iter().position(|p| is_word(p, keyword)) else {
            return Vec::new();
        };
        let mut at = at + 1;
        if pieces
            .get(at..at + 3)
            .is_some_and(|w| is_word(w[0], "if") && is_word(w[1], "not") && is_word(w[2], "exists"))
        {
            at += 3;
        }
        at += usize::from(pieces.get(at).is_some_and(|p| is_word(p, "only")));
        name_parts(&pieces[at..]).0
    }

    pub(crate) fn search_path(&self) -> Option<Vec<String>> {
        if self.starts_with("select") {
            let text = self.sql();
            let caps = SET_CONFIG.captures(&text)?;
            return Some(path_list(&caps[1]));
        }
        if !self.starts_with("set") {
            return None;
        }
        let pieces: Vec<&Piece> = self.pieces.iter().filter(|p| significant(p)).collect();
        let mut at = 1;
        if pieces
            .get(at)
            .is_some_and(|p| is_word(p, "session") || is_word(p, "local"))
        {
            at += 1;
        }
        if !pieces.get(at).is_some_and(|p| is_word(p, "search_path")) {
            return None;
        }
        at += 1;
        if !pieces
            .get(at)
            .is_some_and(|p| is_word(p, "to") || is_punct(p, "="))
        {
            return None;
        }
        let items: Vec<String> = pieces[at + 1..]
            .iter()
            .filter(|p| !is_punct(p, ","))
            .map(|p| unquote(p.1))
            .collect();
        if items.len() == 1 && items[0] == "default" && pieces[at + 1].0 == Kind::Word {
            return Some(vec!["public".to_string()]);
        }
        Some(items)
    }

    pub(crate) fn table_name(&self) -> String {
        self.name_after("table", |p| is_punct(p, "("))
    }

    pub(crate) fn view_name(&self) -> String {
        self.name_after("view", |p| {
            is_punct(p, "(") || is_word(p, "as") || is_word(p, "comment")
        })
    }

    fn name_after(&self, keyword: &str, ends: impl Fn(&Piece) -> bool) -> String {
        let start = self
            .pieces
            .iter()
            .position(|p| is_word(p, keyword))
            .map_or(0, |at| at + 1);
        let end = self
            .pieces
            .iter()
            .skip(start)
            .position(ends)
            .map_or(self.pieces.len(), |at| start + at);
        let name = render(&self.pieces[start..end]);
        let name = name.trim();
        let prefix = "if not exists";
        match name.get(..prefix.len()) {
            Some(head) if head.eq_ignore_ascii_case(prefix) => name[prefix.len()..].trim(),
            _ => name,
        }
        .to_string()
    }

    pub(crate) fn without_temporal_keys(&self) -> Option<String> {
        if !self.has_word("overlaps") && !self.has_word("period") {
            return None;
        }
        let pieces = &self.pieces;
        let sig: Vec<usize> = significant_at(pieces);
        let mut cut = vec![false; pieces.len()];
        for pair in sig.windows(2) {
            if is_word(&pieces[pair[0]], "without") && is_word(&pieces[pair[1]], "overlaps") {
                cut[pair[0]..=pair[1]].fill(true);
            }
        }
        let open = pieces.iter().position(|p| is_punct(p, "("));
        if let Some((open, close)) = open
            .filter(|_| self.is_create_table())
            .and_then(|open| Some((open, matching_paren(pieces, open)?)))
        {
            let (mut depth, mut from) = (0usize, open);
            for at in open + 1..=close {
                let piece = &pieces[at];
                match piece {
                    _ if depth == 0 && (is_punct(piece, ",") || at == close) => {
                        let item = &pieces[from + 1..at];
                        let words = |w: &str| item.iter().any(|p| is_word(p, w));
                        if words("foreign") && words("period") {
                            let end = if from == open && at < close {
                                at + 1
                            } else {
                                at
                            };
                            cut[from + usize::from(from == open)..end].fill(true);
                        }
                        from = at;
                    }
                    (Kind::Punct, "(") => depth += 1,
                    (Kind::Punct, ")") => depth -= 1,
                    _ => {}
                }
            }
        }
        cut.contains(&true).then(|| {
            pieces
                .iter()
                .zip(&cut)
                .filter(|(_, &cut)| !cut)
                .map(|(&(kind, text), _)| if kind == Kind::Comment { " " } else { text })
                .collect()
        })
    }

    pub(crate) fn without_like(&self, placeholders: bool) -> Option<(String, Vec<Like>)> {
        let pieces = &self.pieces;
        let open = pieces.iter().position(|p| is_punct(p, "("))?;
        let close = matching_paren(pieces, open)?;
        let items = split_top_level(&pieces[open + 1..close], ",");
        let is_like = |item: &&[Piece]| {
            item.iter()
                .find(|p| significant(p))
                .is_some_and(|p| is_word(p, "like"))
        };
        if !items.iter().any(is_like) {
            return None;
        }
        let prefix = if placeholders {
            unused_prefix(&render(pieces).to_lowercase())
        } else {
            LIKE_COLUMN.to_string()
        };
        let mut kept = Vec::new();
        let mut sources = Vec::new();
        for item in items {
            let sig: Vec<&Piece> = item.iter().filter(|p| significant(p)).collect();
            if sig.first().is_some_and(|p| is_word(p, "like")) {
                let column = format!("{prefix}{}", sources.len());
                if placeholders {
                    kept.push(format!("{column} int"));
                }
                sources.push((column, name_parts(&sig[1..]).0));
            } else {
                kept.push(render(item));
            }
        }
        (!sources.is_empty()).then(|| {
            (
                format!(
                    "{}{}{}",
                    render(&pieces[..=open]),
                    kept.join(","),
                    render(&pieces[close..])
                ),
                sources,
            )
        })
    }

    pub(crate) fn without_partitioning(&self) -> Option<String> {
        let pieces = &self.pieces;
        let open = pieces.iter().position(|p| is_punct(p, "("))?;
        let close = matching_paren(pieces, open)?;
        let sig: Vec<usize> = (close + 1..pieces.len())
            .filter(|&at| significant(&pieces[at]))
            .collect();
        let at = sig.windows(2).find_map(|pair| {
            (is_word(&pieces[pair[0]], "partition") && is_word(&pieces[pair[1]], "by"))
                .then_some(pair[0])
        })?;
        Some(render(&pieces[..at]).trim_end().to_string())
    }

    pub(crate) fn alter_actions(&self) -> Option<String> {
        let sig = significant_at(&self.pieces);
        let words: Vec<&Piece> = sig.iter().filter_map(|&at| self.pieces.get(at)).collect();
        let is = |at: usize, word: &str| words.get(at).is_some_and(|p| is_word(p, word));
        let mut at = 2;
        at += 2 * usize::from(is(at, "if"));
        at += usize::from(is(at, "only"));
        let (_, used) = name_parts(words.get(at..)?);
        let start = *sig.get(at + used)?;
        let (head, actions) = self.pieces.split_at_checked(start)?;
        let head = render(head);
        let mut actions = split_top_level(actions, ",");
        if actions.len() < 2 || head.len() > MAX_ALTER_HEAD {
            return None;
        }
        let drops = |action: &&[Piece]| {
            let mut words = action.iter().filter(|p| significant(p));
            words.next().is_some_and(|p| is_word(p, "drop"))
        };
        actions.sort_by_key(|action| !drops(action));
        let alone = |action: &&[Piece]| format!("{head} {};", render(action).trim());
        Some(actions.iter().map(alone).collect())
    }

    pub(crate) fn view_as_table(&self) -> Option<String> {
        let sig = significant_at(&self.pieces);
        let is_view = |at: &&usize| self.pieces.get(**at).is_some_and(|p| is_word(p, "view"));
        let (_, named) = self
            .pieces
            .split_at_checked(sig.iter().find(is_view)? + 1)?;
        Some(format!("ALTER TABLE{}", render(named)))
    }

    pub(crate) fn respelled_mysql_alter(&self) -> Option<String> {
        let pieces = &self.pieces;
        let sig: Vec<usize> = significant_at(pieces);
        let word = |i: usize, w: &str| sig.get(i).is_some_and(|&at| is_word(&pieces[at], w));
        let comma = |i: usize| sig.get(i).is_some_and(|&at| is_punct(&pieces[at], ","));
        let mut edits: Vec<(usize, usize, String)> = Vec::new();
        for (i, &at) in sig.iter().enumerate() {
            if word(i, "add") {
                let open = sig[i + usize::from(word(i + 1, "column")) + 1..]
                    .first()
                    .copied();
                let Some(open) = open.filter(|&open| is_punct(&pieces[open], "(")) else {
                    continue;
                };
                let Some(close) = matching_paren(pieces, open) else {
                    continue;
                };
                let columns: Vec<String> = split_top_level(&pieces[open + 1..close], ",")
                    .iter()
                    .map(|item| format!("ADD COLUMN {}", render(item).trim()))
                    .collect();
                edits.push((at, close + 1, columns.join(", ")));
            } else if word(i, "rename")
                && (word(i + 1, "index") || word(i + 1, "key"))
                && word(i + 3, "to")
            {
                let Some(&name) = sig.get(i + 4) else {
                    continue;
                };
                if i > 0 && comma(i - 1) {
                    edits.push((sig[i - 1], name + 1, String::new()));
                } else if comma(i + 5) {
                    edits.push((
                        at,
                        sig.get(i + 6).copied().unwrap_or(sig[i + 5] + 1),
                        String::new(),
                    ));
                }
            }
        }
        if edits.is_empty() {
            return None;
        }
        let (mut out, mut from) = (String::new(), 0);
        for (start, end, text) in edits {
            if start >= from {
                out.push_str(&render(&pieces[from..start]));
                out.push_str(&text);
                from = end;
            }
        }
        Some(out + &render(&pieces[from..]))
    }

    pub(crate) fn composite_as_table(&self) -> String {
        let mut nth = 0;
        self.pieces
            .iter()
            .map(|piece| {
                nth += usize::from(significant(piece));
                match *piece {
                    _ if nth == 2 && is_word(piece, "type") => "TABLE",
                    _ if is_word(piece, "attribute") => "COLUMN",
                    _ if is_word(piece, "cascade") || is_word(piece, "restrict") => "",
                    (Kind::Comment, _) => " ",
                    (_, text) => text,
                }
            })
            .collect()
    }

    pub(crate) fn unenforced_constraints(&self) -> Option<(Vec<String>, Vec<String>)> {
        let (kind, table, action) = self.target_and_action("alter")?;
        if kind != "table" || action != ["alter", "constraint"] {
            return None;
        }
        let mut names = Vec::new();
        for action in split_top_level(&self.pieces, ",") {
            let words: Vec<&Piece> = action.iter().filter(|p| significant(p)).collect();
            let at = words
                .windows(2)
                .rposition(|w| is_word(w[0], "alter") && is_word(w[1], "constraint"))?;
            let name = words.get(at + 2)?;
            words[at + 3..]
                .windows(2)
                .any(|w| is_word(w[0], "not") && is_word(w[1], "enforced"))
                .then_some(())?;
            names.push(unquote(name.1));
        }
        Some((table, names))
    }

    pub(crate) fn not_null_constraints(&self) -> Option<NotNulls> {
        let mut sig = self.pieces.iter().filter(|p| significant(p));
        let mut lead = sig.next()?;
        if !is_word(lead, "create") && !is_word(lead, "alter") {
            return None;
        }
        let starts_item = sig.any(|piece| {
            let item = is_punct(lead, ",") || is_punct(lead, "(") || is_word(lead, "add");
            lead = piece;
            item && (is_word(piece, "not") || is_word(piece, "constraint"))
        });
        if !starts_item {
            return None;
        }
        let pieces = &self.pieces;
        if self.is_create_table() {
            let open = pieces.iter().position(|p| is_punct(p, "("))?;
            let close = matching_paren(pieces, open)?;
            let items = split_top_level(&pieces[open + 1..close], ",");
            let found: Vec<Option<NotNull>> =
                items.iter().map(|item| not_null_item(item)).collect();
            if found.iter().all(Option::is_none) {
                return None;
            }
            let mut kept: Vec<(Option<String>, String)> = items
                .iter()
                .zip(&found)
                .filter(|(_, found)| found.is_none())
                .map(|(item, _)| {
                    let lead = item.iter().find(|p| significant(p));
                    let column = lead.filter(|p| !is_word(p, "constraint"));
                    (column.map(|p| unquote(p.1)), render(item))
                })
                .collect();
            let mut constraints = Vec::new();
            for constraint in found.into_iter().flatten() {
                let declared = kept
                    .iter_mut()
                    .find(|(column, _)| column.as_ref() == Some(&constraint.column))
                    .filter(|_| constraint.inherit);
                match (declared, &constraint.name) {
                    (Some((_, item)), Some(name)) => {
                        item.push_str(&format!(" CONSTRAINT {} NOT NULL", quote(name)));
                    }
                    (Some((_, item)), None) => item.push_str(" NOT NULL"),
                    (None, _) => constraints.push(Part::NotNull(NotNull {
                        valid: true,
                        ..constraint
                    })),
                }
            }
            let sig: Vec<&Piece> = pieces[..open].iter().filter(|p| significant(p)).collect();
            let mut at = sig
                .iter()
                .position(|p| is_word(p, "table"))
                .map_or(0, |at| at + 1);
            if sig.get(at).is_some_and(|p| is_word(p, "if")) {
                at += 3;
            }
            let kept: Vec<String> = kept.into_iter().map(|(_, item)| item).collect();
            let rest = format!(
                "{}{}{}",
                render(&pieces[..=open]),
                kept.join(","),
                render(&pieces[close..])
            );
            constraints.insert(0, Part::Rest(rest));
            return Some(NotNulls {
                table: name_parts(&sig[at.min(sig.len())..]).0,
                parts: constraints,
            });
        }
        let (kind, table, _) = self.target_and_action("alter")?;
        if kind != "table" {
            return None;
        }
        let actions = split_top_level(pieces, ",");
        let found: Vec<Option<NotNull>> = actions
            .iter()
            .map(|action| {
                let add = action.iter().position(|p| is_word(p, "add"))?;
                not_null_item(&action[add + 1..])
            })
            .collect();
        if found.iter().all(Option::is_none) {
            return None;
        }
        let sig: Vec<usize> = significant_at(pieces);
        let word = |i: usize, w: &str| sig.get(i).is_some_and(|&at| is_word(&pieces[at], w));
        let mut at = 2;
        let exists = word(at, "if");
        if exists {
            at += 2;
        }
        let only = word(at, "only");
        if only {
            at += 1;
        }
        let named: Vec<&Piece> = sig[at.min(sig.len())..]
            .iter()
            .map(|&i| &pieces[i])
            .collect();
        let body = sig
            .get(at + name_parts(&named).1)
            .copied()
            .unwrap_or(pieces.len());
        let head = render(&pieces[..body]);
        let mut parts: Vec<Part> = Vec::new();
        let mut run: Vec<String> = Vec::new();
        for (n, (action, found)) in actions.iter().zip(found).enumerate() {
            let action = if n == 0 { &actions[0][body..] } else { action };
            match found {
                Some(constraint) => {
                    if !run.is_empty() {
                        parts.push(Part::Rest(format!("{head} {}", run.join(","))));
                        run.clear();
                    }
                    parts.push(Part::NotNull(NotNull {
                        inherit: constraint.inherit && !only,
                        ..constraint
                    }));
                }
                None => run.push(render(action)),
            }
        }
        if !run.is_empty() {
            parts.push(Part::Rest(format!("{head} {}", run.join(","))));
        }
        Some(NotNulls { table, parts })
    }

    pub(crate) fn without_constraints(&self) -> Option<String> {
        let pieces = &self.pieces;
        let open = pieces.iter().position(|p| is_punct(p, "("))?;
        let close = matching_paren(pieces, open)?;
        let mut items = Vec::new();
        let mut changed = false;
        for item in split_top_level(&pieces[open + 1..close], ",") {
            let Some(lead) = item.iter().find(|p| significant(p)) else {
                continue;
            };
            let table_level = lead.0 == Kind::Word
                && [
                    "constraint",
                    "check",
                    "foreign",
                    "unique",
                    "primary",
                    "exclude",
                ]
                .iter()
                .any(|kw| lead.1.eq_ignore_ascii_case(kw));
            if table_level {
                changed = true;
                continue;
            }
            let (kept, dropped) = without_column_clauses(item);
            changed |= dropped;
            items.push(kept);
        }
        changed.then(|| {
            format!(
                "{}{}{}",
                render(&pieces[..=open]),
                items.join(","),
                render(&pieces[close..])
            )
        })
    }
}

static SET_CONFIG: Pattern = pattern!(r"(?is)\bset_config\s*\(\s*'search_path'\s*,\s*'([^']*)'");

fn path_list(text: &str) -> Vec<String> {
    text.split(',')
        .map(unquote)
        .filter(|name| !name.is_empty())
        .collect()
}

pub(crate) fn name_path(text: &str) -> Vec<String> {
    text.split('.').map(unquote).collect()
}

pub(crate) fn unquote(text: &str) -> String {
    let text = text.trim();
    for quote in ['"', '`', '\''] {
        if let Some(inner) = text
            .strip_prefix(quote)
            .and_then(|rest| rest.strip_suffix(quote))
        {
            return inner.replace(&format!("{quote}{quote}"), &quote.to_string());
        }
    }
    text.to_lowercase()
}

pub(crate) fn name_parts(pieces: &[&Piece]) -> (Vec<String>, usize) {
    let mut parts = Vec::new();
    let mut expect_name = true;
    let mut used = 0;
    for piece in pieces {
        if expect_name && matches!(piece.0, Kind::Word | Kind::Quoted) {
            parts.push(unquote(piece.1));
            expect_name = false;
        } else if !expect_name && is_punct(piece, ".") {
            expect_name = true;
        } else {
            break;
        }
        used += 1;
    }
    (parts, used)
}

pub(crate) fn top_level(pieces: &[Piece], wanted: impl Fn(&Piece) -> bool) -> Option<usize> {
    let mut depth = 0usize;
    pieces.iter().position(|piece| {
        match piece.1 {
            "(" | "[" => depth += 1,
            ")" | "]" => depth = depth.saturating_sub(1),
            _ => return depth == 0 && wanted(piece),
        }
        false
    })
}

fn after_mode<'p, 's>(pieces: &'p [Piece<'s>]) -> (bool, &'p [Piece<'s>]) {
    match pieces {
        [first, second, rest @ ..] if is_word(first, "in") && is_word(second, "out") => {
            (false, rest)
        }
        [mode, rest @ ..] if is_word(mode, "out") => (true, rest),
        [mode, rest @ ..]
            if ["in", "inout", "variadic"]
                .iter()
                .any(|word| is_word(mode, word)) =>
        {
            (false, rest)
        }
        _ => (false, pieces),
    }
}

fn parameter(pieces: &[Piece]) -> Parameter {
    let (output, rest) = after_mode(pieces);
    let named = match rest {
        [_, second, ..] => {
            matches!(second.0, Kind::Word | Kind::Quoted)
                && !["varying", "default", "precision"]
                    .iter()
                    .any(|word| is_word(second, word))
        }
        _ => false,
    };
    let (name, rest) = match rest {
        [name, rest @ ..] if named => (Some(unquote(name.1)), rest),
        _ => (None, rest),
    };
    let (output_after_name, rest) = after_mode(rest);
    let refs: Vec<&Piece> = rest.iter().collect();
    Parameter {
        name,
        type_name: name_parts(&refs).0.pop().unwrap_or_default(),
        input: !(output || output_after_name),
    }
}

fn string_text(literal: &str) -> String {
    let dollar_quoted = literal
        .strip_prefix('$')
        .and_then(|rest| rest.split_once('$'))
        .map(|(tag, text)| text.strip_suffix(&format!("${tag}$")).unwrap_or(text));
    dollar_quoted.map_or_else(|| unquote(literal), str::to_string)
}

pub(crate) fn split_statements(sql: &str, mysql: bool) -> Vec<Statement<'_>> {
    statements(sql, mysql).collect()
}

pub(crate) fn statements(sql: &str, mysql: bool) -> impl Iterator<Item = Statement<'_>> {
    let mut scanned = scan(sql, mysql).peekable();
    let mut start = 0;
    std::iter::from_fn(move || loop {
        scanned.peek()?;
        let pieces: Vec<Piece> = scanned
            .by_ref()
            .take_while(|piece| !is_punct(piece, ";"))
            .collect();
        let end = start + pieces.iter().map(|piece| piece.1.len()).sum::<usize>();
        let text = sql.get(start..end).unwrap_or_default();
        start = end + 1;
        if pieces.iter().any(significant) {
            return Some(Statement { pieces, text });
        }
    })
}

pub(crate) fn statement_ranges(sql: &str, mysql: bool) -> Vec<std::ops::Range<usize>> {
    split_statements(sql, mysql)
        .iter()
        .filter_map(|stmt| stmt.range_in(sql))
        .collect()
}

fn unused_prefix(text: &str) -> String {
    let longest = text
        .match_indices(LIKE_COLUMN)
        .map(|(at, _)| {
            text[at + LIKE_COLUMN.len()..]
                .bytes()
                .take_while(|&b| b == b'_')
                .count()
        })
        .max();
    let extra = longest.map_or(0, |run| run + 1);
    format!("{LIKE_COLUMN}{}", "_".repeat(extra))
}

fn split_top_level<'a, 'b>(pieces: &'b [Piece<'a>], sep: &str) -> Vec<&'b [Piece<'a>]> {
    let (mut parts, mut depth, mut from) = (Vec::new(), 0usize, 0);
    for (at, piece) in pieces.iter().enumerate() {
        match piece {
            (Kind::Punct, "(") => depth += 1,
            (Kind::Punct, ")") => depth = depth.saturating_sub(1),
            (Kind::Punct, punct) if depth == 0 && *punct == sep => {
                parts.push(&pieces[from..at]);
                from = at + 1;
            }
            _ => {}
        }
    }
    parts.push(&pieces[from..]);
    parts
}

fn matching_paren(pieces: &[Piece], open: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (at, piece) in pieces.iter().enumerate().skip(open) {
        if is_punct(piece, "(") {
            depth += 1;
        } else if is_punct(piece, ")") {
            depth -= 1;
            if depth == 0 {
                return Some(at);
            }
        }
    }
    None
}

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

fn not_null_item(item: &[Piece]) -> Option<NotNull> {
    let sig: Vec<&Piece> = item.iter().filter(|p| significant(p)).collect();
    let word = |i: usize, w: &str| sig.get(i).is_some_and(|p| is_word(p, w));
    let mut at = 0;
    let name = if word(0, "constraint") {
        at = 2;
        Some(unquote(sig.get(1)?.1))
    } else {
        None
    };
    if !(word(at, "not") && word(at + 1, "null")) {
        return None;
    }
    let column = unquote(sig.get(at + 2)?.1);
    at += 3;
    let inherit = !(word(at, "no") && word(at + 1, "inherit"));
    if !inherit {
        at += 2;
    }
    let valid = !(word(at, "not") && word(at + 1, "valid"));
    if !valid {
        at += 2;
    }
    (at == sig.len()).then_some(NotNull {
        name,
        column,
        inherit,
        valid,
    })
}

fn without_column_clauses(item: &[Piece]) -> (String, bool) {
    let sig: Vec<usize> = (0..item.len())
        .filter(|&at| significant(&item[at]))
        .collect();
    let cols = Cols { item, sig: &sig };
    let mut drop = vec![false; item.len()];
    let mut n = 0;
    while n < sig.len() {
        let at = if cols.word(n, "constraint") && cols.word(n + 2, "check")
            || cols.word(n, "constraint") && cols.word(n + 2, "references")
        {
            n + 2
        } else {
            n
        };
        let end = if cols.word(at, "check") {
            cols.group(at + 1).filter(|&end| end > at + 1)
        } else if cols.word(at, "references") {
            Some(cols.references_end(at))
        } else {
            None
        };
        match end {
            Some(end) => {
                for &piece in &sig[n..end] {
                    drop[piece] = true;
                }
                n = end;
            }
            None => n += 1,
        }
    }
    let kept = item
        .iter()
        .zip(&drop)
        .filter(|(_, &dropped)| !dropped)
        .map(|(&(kind, text), _)| if kind == Kind::Comment { " " } else { text })
        .collect();
    (kept, drop.contains(&true))
}

struct Cols<'a, 'b> {
    item: &'b [Piece<'a>],
    sig: &'b [usize],
}

impl Cols<'_, '_> {
    fn word(&self, n: usize, w: &str) -> bool {
        self.sig
            .get(n)
            .is_some_and(|&at| is_word(&self.item[at], w))
    }

    fn punct(&self, n: usize, ch: &str) -> bool {
        self.sig
            .get(n)
            .is_some_and(|&at| is_punct(&self.item[at], ch))
    }

    fn group(&self, n: usize) -> Option<usize> {
        let close = matching_paren(self.item, *self.sig.get(n).filter(|_| self.punct(n, "("))?)?;
        self.sig.iter().position(|&at| at == close).map(|p| p + 1)
    }

    fn references_end(&self, mut n: usize) -> usize {
        n += 1;
        loop {
            n += 1;
            if !self.punct(n, ".") {
                break;
            }
            n += 1;
        }
        n = self.group(n).unwrap_or(n);
        const CLAUSES: [(&str, usize); 3] = [("match", 2), ("initially", 2), ("deferrable", 1)];
        loop {
            if self.word(n, "on") && (self.word(n + 1, "delete") || self.word(n + 1, "update")) {
                n += 2 + usize::from(self.word(n + 2, "set") || self.word(n + 2, "no")) + 1;
                n = self.group(n).unwrap_or(n);
                continue;
            }
            let fixed = CLAUSES.iter().find(|(word, _)| self.word(n, word));
            let not_deferrable = self.word(n, "not") && self.word(n + 1, "deferrable");
            match fixed.map(|&(_, len)| len).or(not_deferrable.then_some(2)) {
                Some(len) => n += len,
                None => return n.min(self.sig.len()),
            }
        }
    }
}
