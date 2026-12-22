use super::dialect::SqlDialect;
use super::tokens::{arguments, closing, Edit, Kind, Token};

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

pub(super) fn flavored(
    query: &Tokens,
    dialect: SqlDialect,
    edits: &mut Vec<Edit>,
) -> Option<&'static str> {
    match dialect {
        SqlDialect::MARIADB => {
            for i in 0..query.tokens.len() {
                edits.extend(query.sequence_value(i).into_iter().flatten());
                edits.extend(query.column_get(i).into_iter().flatten());
            }
            None
        }
        SqlDialect::COCKROACHDB => query.cockroachdb(edits),
        _ => None,
    }
}

pub(super) struct Tokens<'a> {
    pub(super) sql: &'a str,
    pub(super) tokens: &'a [Token],
}

impl<'a> Tokens<'a> {
    fn text(&self, i: usize) -> &'a str {
        let token = self.tokens.get(i);
        token
            .and_then(|t| self.sql.get(t.start..t.end))
            .unwrap_or_default()
    }

    fn kind(&self, i: usize) -> Option<Kind> {
        self.tokens.get(i).map(|t| t.kind)
    }

    fn words(&self, i: usize, names: &[&str]) -> bool {
        names.iter().enumerate().all(|(k, name)| {
            self.kind(i + k) == Some(Kind::Word) && self.text(i + k).eq_ignore_ascii_case(name)
        })
    }

    fn any_word(&self, i: usize, names: &[&str]) -> bool {
        names.iter().any(|name| self.words(i, &[name]))
    }

    fn sequence_value(&self, i: usize) -> Option<[Edit; 2]> {
        if !self.words(i + 1, &["VALUE", "FOR"]) {
            return None;
        }
        let function = match self.text(i).to_ascii_uppercase().as_str() {
            "NEXT" => "NEXTVAL(",
            "PREVIOUS" => "LASTVAL(",
            _ => return None,
        };
        let named =
            |j: usize| self.kind(j) == Some(Kind::Word) || self.text(j).starts_with(['`', '"']);
        let mut last = i + 3;
        if !named(last) {
            return None;
        }
        while self.text(last + 1) == "." && named(last + 2) {
            last += 2;
        }
        let end = self.tokens.get(last)?.end;
        Some([
            (
                self.tokens.get(i)?.start,
                self.tokens.get(i + 2)?.end,
                function.to_string(),
            ),
            (end, end, ")".to_string()),
        ])
    }

    fn column_get(&self, i: usize) -> Option<[Edit; 2]> {
        if !self.words(i, &["COLUMN_GET"]) {
            return None;
        }
        let typed = arguments(self.tokens, i + 1)
            .into_iter()
            .find(|&j| self.words(j, &["AS"]))?;
        let start = self.tokens.get(i)?.start;
        let at = self.tokens.get(typed)?.start;
        Some([
            (start, start, "CAST(".to_string()),
            (at, at, ") ".to_string()),
        ])
    }

    fn cockroachdb(&self, edits: &mut Vec<Edit>) -> Option<&'static str> {
        let mut travels = false;
        let mut nested = false;
        let mut combined = false;
        let mut depth = 0usize;
        for (i, token) in self.tokens.iter().enumerate() {
            match token.kind {
                Kind::Open => depth += 1,
                Kind::Close => depth = depth.saturating_sub(1),
                _ => {}
            }
            combined |= depth == 0 && self.any_word(i, &["UNION", "INTERSECT", "EXCEPT"]);
            if self.words(i, &["UPSERT", "INTO"]) {
                edits.push((token.start, token.end, "INSERT".to_string()));
                edits.extend(self.on_conflict(i));
            }
            if self.words(i, &["AS", "OF", "SYSTEM", "TIME"]) {
                let last = self.until(i + 4, |j| {
                    self.kind(j) == Some(Kind::Comma) || self.any_word(j, &AFTER_SYSTEM_TIME)
                });
                let end = self.tokens.get(last).map_or(self.sql.len(), |t| t.start);
                edits.push((token.start, end, String::new()));
                travels = true;
                nested |= depth > 0;
            }
        }
        (travels && (nested || combined))
            .then_some("CockroachDB takes `AS OF SYSTEM TIME` only on a top-level statement")
    }

    fn until(&self, from: usize, stop: impl Fn(usize) -> bool) -> usize {
        let mut depth = 0usize;
        self.tokens
            .iter()
            .enumerate()
            .skip(from)
            .find(|&(j, token)| {
                let at_top = depth == 0;
                match token.kind {
                    Kind::Open => depth += 1,
                    Kind::Close if at_top => return true,
                    Kind::Close => depth -= 1,
                    _ => {}
                }
                at_top && (self.text(j) == ";" || stop(j))
            })
            .map_or(self.tokens.len(), |(j, _)| j)
    }

    fn on_conflict(&self, i: usize) -> Option<Edit> {
        let mut open = i + 3;
        while self.text(open) == "." {
            open += 2;
        }
        if self.words(open, &["AS"]) {
            open += 2;
        }
        if self.kind(open) != Some(Kind::Open) {
            return None;
        }
        let close = closing(self.tokens, open)?;
        let set: Vec<String> = arguments(self.tokens, open)
            .into_iter()
            .filter(|&j| self.kind(j) == Some(Kind::Word))
            .map(|j| format!("{0} = excluded.{0}", self.text(j)))
            .collect();
        let end = self.until(close + 1, |j| self.words(j, &["RETURNING"]));
        let (at, space) = match self.words(end, &["RETURNING"]) {
            true => (self.tokens.get(end)?.start, " "),
            false => (self.tokens.get(end - 1)?.end, ""),
        };
        let update = format!(" ON CONFLICT DO UPDATE SET {}{space}", set.join(", "));
        Some((at, at, update))
    }
}
