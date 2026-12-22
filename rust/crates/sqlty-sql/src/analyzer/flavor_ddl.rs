use std::borrow::Cow;

use super::dialect::SqlDialect;
use super::flavors::Tokens;
use super::tokens::{apply, tokens, Edit, Kind};

const MARIADB_ELEMENTS: [&[&str]; 3] =
    [&["VECTOR", "INDEX"], &["VECTOR", "KEY"], &["PERIOD", "FOR"]];

const MARIADB_WORDS: [(&[&str], &str); 8] = [
    (&["WITH", "SYSTEM", "VERSIONING"], ""),
    (&["WITHOUT", "SYSTEM", "VERSIONING"], ""),
    (&["GENERATED", "ALWAYS", "AS", "ROW", "START"], "NOT NULL"),
    (&["GENERATED", "ALWAYS", "AS", "ROW", "END"], "NOT NULL"),
    (&["AS", "ROW", "START"], "NOT NULL"),
    (&["AS", "ROW", "END"], "NOT NULL"),
    (&["PERSISTENT"], "STORED"),
    (&["IGNORED"], ""),
];

pub(super) fn flavored_ddl(sql: &str, dialect: SqlDialect) -> Cow<'_, str> {
    if dialect != SqlDialect::MARIADB {
        return Cow::Borrowed(sql);
    }
    let tokens = tokens(sql, dialect);
    let query = Tokens {
        sql,
        tokens: &tokens,
    };
    let mut edits = Vec::new();
    for i in 0..tokens.len() {
        edits.extend(query.sequence_value(i).into_iter().flatten());
        edits.extend(query.mariadb_words(i));
    }
    if let Some(open) = query.table_body() {
        query.drop_elements(open, &MARIADB_ELEMENTS, &mut edits);
    }
    apply(sql, edits)
}

impl Tokens<'_> {
    fn table_body(&self) -> Option<usize> {
        let table = (0..4).find(|&i| self.words(i, &["TABLE"]))?;
        let open = (table..self.tokens.len()).find(|&i| self.kind(i) == Some(Kind::Open))?;
        if !self.words(0, &["CREATE"]) || (table..open).any(|i| self.words(i, &["AS"])) {
            return None;
        }
        Some(open)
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
