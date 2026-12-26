use std::borrow::Cow;

use super::dialect::SqlDialect;
use super::flavors::Tokens;
use super::tokens::{apply, closing, tokens, Edit, Kind};

const COLUMN_OPTIONS: [&str; 12] = [
    "NOT",
    "NULL",
    "DEFAULT",
    "PRIMARY",
    "UNIQUE",
    "CHECK",
    "REFERENCES",
    "CONSTRAINT",
    "COLLATE",
    "AS",
    "CREATE",
    "FAMILY",
];

const REFERENCE_ACTIONS: [&str; 4] = ["CASCADE", "RESTRICT", "SET", "NO"];

const COCKROACHDB_ELEMENTS: [&[&str]; 5] = [
    &["INDEX"],
    &["INVERTED", "INDEX"],
    &["VECTOR", "INDEX"],
    &["FAMILY"],
    &["UNIQUE", "INVERTED", "INDEX"],
];

const COCKROACHDB_KEYS: [&[&str]; 3] = [&["UNIQUE"], &["PRIMARY", "KEY"], &["CONSTRAINT"]];

const MARIADB_ELEMENTS: [&[&str]; 3] =
    [&["VECTOR", "INDEX"], &["VECTOR", "KEY"], &["PERIOD", "FOR"]];

const MARIADB_WORDS: [(&[&str], &str); 6] = [
    (&["WITH", "SYSTEM", "VERSIONING"], ""),
    (&["WITHOUT", "SYSTEM", "VERSIONING"], ""),
    (&["GENERATED", "ALWAYS", "AS", "ROW", "START"], "NOT NULL"),
    (&["GENERATED", "ALWAYS", "AS", "ROW", "END"], "NOT NULL"),
    (&["AS", "ROW", "START"], "NOT NULL"),
    (&["AS", "ROW", "END"], "NOT NULL"),
];

pub(super) fn flavored_ddl(sql: &str, dialect: SqlDialect) -> Cow<'_, str> {
    if !matches!(dialect, SqlDialect::MARIADB | SqlDialect::COCKROACHDB) {
        return Cow::Borrowed(sql);
    }
    let tokens = tokens(sql, dialect);
    let query = Tokens {
        sql,
        tokens: &tokens,
    };
    let mut edits = Vec::new();
    match (dialect, query.table_body()) {
        (SqlDialect::MARIADB, body) => {
            for i in 0..tokens.len() {
                edits.extend(query.sequence_value(i).into_iter().flatten());
                edits.extend(query.mariadb_words(i));
                edits.extend(query.persistent(i));
                edits.extend(query.ignored(i));
            }
            if let Some((open, _)) = body {
                query.drop_elements(open, &MARIADB_ELEMENTS, &mut edits);
            }
        }
        (_, Some((open, close))) => {
            query.drop_elements(open, &COCKROACHDB_ELEMENTS, &mut edits);
            query.cockroachdb_elements(open, &mut edits);
            edits.extend(query.after_body(close));
            edits.extend((0..tokens.len()).filter_map(|i| query.annotation(i)));
        }
        _ => {}
    }
    apply(sql, edits)
}

impl Tokens<'_> {
    fn table_body(&self) -> Option<(usize, usize)> {
        let table = (0..4).find(|&i| self.words(i, &["TABLE"]))?;
        let open = (table..self.tokens.len()).find(|&i| self.kind(i) == Some(Kind::Open))?;
        if !self.words(0, &["CREATE"]) || (table..open).any(|i| self.words(i, &["AS"])) {
            return None;
        }
        Some((open, closing(self.tokens, open)?))
    }

    fn elements(&self, open: usize) -> Vec<(usize, usize)> {
        let mut found = Vec::new();
        let mut from = open + 1;
        while from < self.tokens.len() {
            let end = self.until(from, |j| self.kind(j) == Some(Kind::Comma));
            found.push((from, end));
            if self.kind(end) != Some(Kind::Comma) {
                break;
            }
            from = end + 1;
        }
        found
    }

    fn drop_elements(&self, open: usize, starts: &[&[&str]], edits: &mut Vec<Edit>) {
        for (from, end) in self.elements(open) {
            let keyed = (from..end).any(|i| self.kind(i) == Some(Kind::Open));
            if !keyed || !starts.iter().any(|words| self.words(from, words)) {
                continue;
            }
            edits.extend(self.dropped(open, from, end));
        }
    }

    fn dropped(&self, open: usize, from: usize, end: usize) -> Option<Edit> {
        match from == open + 1 {
            true => self.replaced(from, end + 1, ""),
            false => self.replaced(from - 1, end, ""),
        }
    }

    fn cockroachdb_elements(&self, open: usize, edits: &mut Vec<Edit>) {
        for (from, end) in self.elements(open) {
            if COCKROACHDB_KEYS.iter().any(|words| self.words(from, words)) {
                edits.extend(self.key(open, from, end));
            } else {
                self.column(from, end, edits);
            }
        }
    }

    fn key(&self, body: usize, from: usize, end: usize) -> Option<Edit> {
        let index = self.words(from, &["UNIQUE", "INDEX"]);
        let keyed = self.words(from, &["UNIQUE"])
            || (from..end).any(|i| self.words(i, &["PRIMARY", "KEY"]));
        let opens = |i: &usize| self.kind(*i) == Some(Kind::Open);
        let open = (from..end).find(opens)?;
        let close = closing(self.tokens, open)?;
        let partial =
            (close..end).any(|i| self.words(i, &["WHERE"])) || (open + 1..close).any(|i| opens(&i));
        match index && partial {
            true => self.dropped(body, from, end),
            false => self.replaced(close + 1, end, "").filter(|_| keyed),
        }
    }

    fn column(&self, from: usize, end: usize, edits: &mut Vec<Edit>) {
        for i in from + 1..end {
            let generated = self.words(i, &["AS"])
                && self.kind(i + 1) == Some(Kind::Open)
                && !self.words(i - 1, &["ALWAYS"]);
            if self.words(i, &["NOT", "VISIBLE"]) {
                edits.extend(self.replaced(i, i + 2, "INVISIBLE"));
            } else if generated {
                edits.extend(self.replaced(i, i + 1, "GENERATED ALWAYS AS"));
            } else {
                edits.extend(self.column_option(i, end));
            }
        }
    }

    fn column_option(&self, i: usize, end: usize) -> Option<Edit> {
        if self.words(i, &["VIRTUAL"]) {
            return self.replaced(i, i + 1, "STORED");
        }
        if self.words(i, &["USING", "HASH"]) {
            return self.replaced(i, end, "");
        }
        if self.words(i, &["ON", "UPDATE"]) && !self.any_word(i + 2, &REFERENCE_ACTIONS) {
            let last = self.until(i + 2, |j| j >= end || self.any_word(j, &COLUMN_OPTIONS));
            return self.replaced(i, last, "");
        }
        None
    }

    fn after_body(&self, close: usize) -> Option<Edit> {
        let last = self.tokens.len();
        let tail = self.words(close + 1, &["WITH"])
            || self.words(close + 1, &["LOCALITY"])
            || self.words(close + 1, &["PARTITION"]);
        let selects = (close..last).any(|i| self.words(i, &["AS"]));
        self.replaced(close + 1, last, "")
            .filter(|_| tail && !selects)
    }

    fn persistent(&self, i: usize) -> Option<Edit> {
        let last = i
            .checked_sub(1)
            .filter(|_| self.words(i, &["PERSISTENT"]))?;
        let mut depth = 0usize;
        let open = (0..i).rev().find(|&j| {
            match self.kind(j) {
                Some(Kind::Close) => depth += 1,
                Some(Kind::Open) => depth = depth.saturating_sub(1),
                _ => {}
            }
            depth == 0
        })?;
        let generated = open < last && self.words(open.checked_sub(1)?, &["AS"]);
        self.replaced(i, i + 1, "STORED").filter(|_| generated)
    }

    fn ignored(&self, i: usize) -> Option<Edit> {
        if !self.words(i, &["IGNORED"]) {
            return None;
        }
        let from = match i.checked_sub(1) {
            Some(not) if self.words(not, &["NOT"]) => not,
            _ => i,
        };
        let mut depth = 0usize;
        let mut keyed = false;
        for j in (0..from).rev() {
            match (self.kind(j)?, depth) {
                (Kind::Close, _) => {
                    depth += 1;
                    keyed = true;
                }
                (Kind::Open | Kind::Comma, 0) => return None,
                (Kind::Open, _) => depth -= 1,
                (Kind::Word, 0) if self.any_word(j, &["KEY", "INDEX"]) => {
                    return self.replaced(from, i + 1, "").filter(|_| keyed);
                }
                _ => {}
            }
        }
        None
    }

    fn mariadb_words(&self, i: usize) -> Option<Edit> {
        let (words, text) = MARIADB_WORDS
            .iter()
            .find(|(words, _)| self.words(i, words))?;
        self.replaced(i, i + words.len(), text)
    }

    fn replaced(&self, from: usize, to: usize, text: &str) -> Option<Edit> {
        let start = self.tokens.get(from)?.start;
        let end = self.tokens.get(to.checked_sub(1)?)?.end;
        (start < end).then(|| (start, end, text.to_string()))
    }
}
