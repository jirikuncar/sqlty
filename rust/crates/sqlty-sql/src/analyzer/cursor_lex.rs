use std::ops::Range;

pub(super) const RELATION_CLAUSES: [&str; 5] = ["FROM", "JOIN", "UPDATE", "INTO", "TABLE"];
pub(super) const COLUMN_CLAUSES: [&str; 8] = [
    "SELECT",
    "WHERE",
    "ON",
    "BY",
    "HAVING",
    "SET",
    "RETURNING",
    "DISTINCT",
];
const OPERATOR_WORDS: [&str; 10] = [
    "AND", "OR", "NOT", "WHEN", "THEN", "ELSE", "IN", "LIKE", "ILIKE", "BETWEEN",
];

pub(super) fn ends_item(tok: &Tok) -> bool {
    let starts = |words: &[&str]| words.iter().any(|w| tok.text.eq_ignore_ascii_case(w));
    if tok.word {
        return !starts(&COLUMN_CLAUSES) && !starts(&OPERATOR_WORDS);
    }
    matches!(tok.text.as_str(), ")" | "?") || tok.text.starts_with('\'')
}

pub(super) fn is_keyword(word: &str) -> bool {
    [
        "WHERE",
        "JOIN",
        "INNER",
        "LEFT",
        "RIGHT",
        "FULL",
        "CROSS",
        "ON",
        "USING",
        "TABLESAMPLE",
        "GROUP",
        "ORDER",
        "HAVING",
        "LIMIT",
        "SET",
        "RETURNING",
        "UNION",
        "NATURAL",
        "WINDOW",
        "VALUES",
        "SELECT",
        "DEFAULT",
        "OFFSET",
        "FETCH",
        "FOR",
        "LATERAL",
    ]
    .iter()
    .any(|w| word.eq_ignore_ascii_case(w))
}

pub(super) fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '$'
}

pub(super) struct Tok {
    pub(super) text: String,
    pub(super) word: bool,
    pub(super) span: Range<usize>,
    pub(super) depth: usize,
}

pub(super) fn lex(text: &str) -> Option<Vec<Tok>> {
    tokens(text).ok()
}

pub(super) fn string_end(rest: &str) -> Option<usize> {
    let mut at = 0;
    loop {
        at += rest[at..].find('\'')? + 1;
        if !rest[at..].starts_with('\'') {
            return Some(at);
        }
        at += 1;
    }
}

pub(super) fn tokens(text: &str) -> Result<Vec<Tok>, usize> {
    let mut tokens = Vec::new();
    let mut depth = 0usize;
    let mut chars = text.char_indices().peekable();
    while let Some((start, c)) = chars.next() {
        let rest = &text[start..];
        let skip_to = |end: Option<usize>| end.map(|end| start + end);
        let end = match c {
            _ if c.is_whitespace() => continue,
            '-' if rest.starts_with("--") => skip_to(rest.find('\n').map(|n| n + 1)),
            '/' if rest.starts_with("/*") => skip_to(rest.find("*/").map(|n| n + 2)),
            '\'' => {
                let end = skip_to(string_end(&rest[1..]).map(|n| n + 1)).ok_or(start)?;
                tokens.push(Tok {
                    text: text[start..end].to_string(),
                    word: false,
                    span: start..end,
                    depth,
                });
                Some(end)
            }
            '"' | '`' => {
                let end = rest[1..].find(c).map_or(text.len(), |n| start + n + 2);
                tokens.push(Tok {
                    text: text[start..end].to_string(),
                    word: true,
                    span: start..end,
                    depth,
                });
                Some(end)
            }
            _ if is_word(c) => {
                let end = rest.find(|c| !is_word(c)).map_or(text.len(), |n| start + n);
                tokens.push(Tok {
                    text: text[start..end].to_string(),
                    word: true,
                    span: start..end,
                    depth,
                });
                Some(end)
            }
            _ => {
                if c == ')' {
                    depth = depth.saturating_sub(1);
                }
                tokens.push(Tok {
                    text: c.to_string(),
                    word: false,
                    span: start..start + c.len_utf8(),
                    depth,
                });
                if c == '(' {
                    depth += 1;
                }
                Some(start + c.len_utf8())
            }
        };
        let end = end.ok_or(start)?;
        while chars.peek().is_some_and(|&(at, _)| at < end) {
            chars.next();
        }
    }
    Ok(tokens)
}
