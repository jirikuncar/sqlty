use super::tokens::{arguments, Edit, Kind, Token};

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

    pub(super) fn kind(&self, i: usize) -> Option<Kind> {
        self.tokens.get(i).map(|t| t.kind)
    }

    pub(super) fn words(&self, i: usize, names: &[&str]) -> bool {
        names.iter().enumerate().all(|(k, name)| {
            self.kind(i + k) == Some(Kind::Word) && self.text(i + k).eq_ignore_ascii_case(name)
        })
    }

    fn named(&self, i: usize) -> bool {
        self.kind(i) == Some(Kind::Word) || self.text(i).starts_with(['`', '"'])
    }

    pub(super) fn sequence_value(&self, i: usize) -> Option<[Edit; 2]> {
        if !self.words(i + 1, &["VALUE", "FOR"]) {
            return None;
        }
        let function = match self.text(i).to_ascii_uppercase().as_str() {
            "NEXT" => "NEXTVAL(",
            "PREVIOUS" => "LASTVAL(",
            _ => return None,
        };
        let mut last = i + 3;
        if !self.named(last) {
            return None;
        }
        while self.text(last + 1) == "." && self.named(last + 2) {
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

    pub(super) fn column_get(&self, i: usize) -> Option<[Edit; 2]> {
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

    pub(super) fn until(&self, from: usize, stop: impl Fn(usize) -> bool) -> usize {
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
}
