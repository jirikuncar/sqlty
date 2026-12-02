use std::ops::Range;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Str,
    Comment,
    Name,
    Newline,
    Op,
    Error,
}

#[derive(Clone, Debug)]
pub(crate) struct Token {
    pub kind: Kind,
    pub span: Range<usize>,
    /// Bracket depth; a bracket and its match share it.
    pub depth: usize,
}

impl Token {
    pub(crate) fn prefix(&self, source: &str) -> String {
        let text = &source[self.span.clone()];
        text[..text.find(['"', '\'']).unwrap_or(0)].to_ascii_lowercase()
    }

    pub(crate) fn is_plain(&self, source: &str) -> bool {
        self.kind == Kind::Str && matches!(self.prefix(source).as_str(), "" | "u")
    }
}

fn is_name_byte(byte: u8) -> bool {
    byte.is_ascii_alphanumeric() || byte == b'_' || byte == b'.' || byte >= 0x80
}

fn is_string_prefix(prefix: &str) -> bool {
    matches!(
        prefix.to_ascii_lowercase().as_str(),
        "u" | "r" | "b" | "f" | "t" | "br" | "rb" | "fr" | "rf" | "tr" | "rt"
    )
}

fn has_fields(prefix: &str) -> bool {
    prefix.contains(['f', 'F', 't', 'T'])
}

pub(crate) fn string_end(bytes: &[u8], at: usize, fields: bool) -> Option<usize> {
    let quote = bytes[at];
    let len = if bytes[at..].starts_with(&[quote; 3]) {
        3
    } else {
        1
    };
    let mut i = at + len;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' if fields && matches!(bytes.get(i + 1), Some(b'{' | b'}')) => i += 1,
            b'\\' if bytes[i + 1..].starts_with(b"\r\n") => i += 3,
            b'\\' => i += 2,
            b'\n' if len == 1 => return None,
            b'{' if fields && bytes.get(i + 1) == Some(&b'{') => i += 2,
            b'{' if fields => i = field_end(bytes, i + 1, len == 3)?,
            byte if byte == quote && bytes[i..].starts_with(&bytes[at..at + len]) => {
                return Some(i + len)
            }
            _ => i += 1,
        }
    }
    None
}

pub(crate) fn field_end(bytes: &[u8], mut i: usize, triple: bool) -> Option<usize> {
    let mut depth = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'"' | b'\'' => i = string_end(bytes, i, false)?,
            byte if is_name_byte(byte) => {
                let start = i;
                while i < bytes.len() && is_name_byte(bytes[i]) {
                    i += 1;
                }
                let prefix = std::str::from_utf8(&bytes[start..i]).unwrap_or_default();
                if matches!(bytes.get(i), Some(b'"' | b'\'')) && is_string_prefix(prefix) {
                    i = string_end(bytes, i, has_fields(prefix))?;
                }
            }
            b'(' | b'[' | b'{' => {
                depth += 1;
                i += 1;
            }
            b'}' if depth == 0 => return Some(i + 1),
            b')' | b']' | b'}' => {
                depth = depth.saturating_sub(1);
                i += 1;
            }
            b':' if depth == 0 => return spec_end(bytes, i + 1, triple),
            b'#' => {
                i = bytes[i..]
                    .iter()
                    .position(|&b| b == b'\n')
                    .map_or(bytes.len(), |n| i + n);
            }
            _ => i += 1,
        }
    }
    None
}

fn spec_end(bytes: &[u8], mut i: usize, triple: bool) -> Option<usize> {
    while i < bytes.len() {
        match bytes[i] {
            b'{' => i = field_end(bytes, i + 1, triple)?,
            b'}' => return Some(i + 1),
            b'\n' if !triple => return None,
            _ => i += 1,
        }
    }
    None
}

fn starts_statement(source: &str, at: usize) -> bool {
    let line = &source[at..source[at..].find('\n').map_or(source.len(), |n| at + n)];
    let word = line
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .next()
        .unwrap_or_default();
    matches!(word, "def" | "class" | "import") || (word == "from" && line.contains(" import "))
}

fn lex(source: &str, i: usize) -> (Kind, usize) {
    let bytes = source.as_bytes();
    let line_end = || source[i..].find('\n').map_or(bytes.len(), |n| i + n);
    let string = |at: usize, fields: bool| match string_end(bytes, at, fields) {
        Some(end) => (Kind::Str, end),
        None => (Kind::Error, line_end().max(at + 1)),
    };
    match bytes[i] {
        b'\n' => (Kind::Newline, i + 1),
        b'#' => (Kind::Comment, line_end()),
        b'"' | b'\'' => string(i, false),
        byte if is_name_byte(byte) => {
            let mut j = i;
            while j < bytes.len() && is_name_byte(bytes[j]) {
                j += 1;
            }
            let prefix = &source[i..j];
            if matches!(bytes.get(j), Some(b'"' | b'\'')) && is_string_prefix(prefix) {
                string(j, has_fields(prefix))
            } else {
                (Kind::Name, j)
            }
        }
        _ => (
            Kind::Op,
            i + source[i..].chars().next().map_or(1, char::len_utf8),
        ),
    }
}

pub(crate) fn string_at(source: &str, pos: usize) -> Option<usize> {
    match source[pos..].starts_with(|c: char| !c.is_whitespace()) {
        true => Some(lex(source, pos))
            .filter(|(kind, _)| *kind == Kind::Str)
            .map(|(_, end)| end),
        false => None,
    }
}

pub(crate) fn tokenize(source: &str) -> Vec<Token> {
    let bytes = source.as_bytes();
    let mut tokens = Vec::new();
    let (mut i, mut depth) = (0, 0usize);
    while i < bytes.len() {
        match bytes[i] {
            b' ' | b'\t' | b'\r' | b'\x0c' => {
                i += 1;
                continue;
            }
            b'\\' if bytes[i + 1..].starts_with(b"\r\n") => {
                i += 3;
                continue;
            }
            b'\\' if bytes.get(i + 1) == Some(&b'\n') => {
                i += 2;
                continue;
            }
            b'\n' if depth > 0 && !starts_statement(source, i + 1) => {
                i += 1;
                continue;
            }
            b'\n' => depth = 0,
            _ => {}
        }
        let (kind, end) = lex(source, i);
        let token_depth = match bytes[i] {
            b'(' | b'[' | b'{' if kind == Kind::Op => {
                depth += 1;
                depth - 1
            }
            b')' | b']' | b'}' if kind == Kind::Op => {
                depth = depth.saturating_sub(1);
                depth
            }
            _ => depth,
        };
        tokens.push(Token {
            kind,
            span: i..end,
            depth: token_depth,
        });
        i = end;
    }
    tokens
}

#[cfg(test)]
#[cfg_attr(coverage_nightly, coverage(off))]
mod tests {
    use super::*;
    use crate::scan::Scan;

    fn texts(source: &str) -> Vec<(Kind, &str)> {
        tokenize(source)
            .into_iter()
            .map(|t| (t.kind, &source[t.span]))
            .collect()
    }

    #[test]
    fn test_string_literals_skip_past_prefixed_strings() {
        let source = "# it's\nf = f\"a\" + br'\\'\"' + 'it\\'s' + u\"c\"\nh = \"b\"\n";
        let spans: Vec<&str> = Scan::new(source, "SQL")
            .plain_literals()
            .map(|(start, end)| &source[start..end])
            .collect();
        assert_eq!(spans, vec!["'it\\'s'", "u\"c\"", "\"b\""]);
    }

    #[test]
    fn test_keyword_then_string() {
        for source in ["return\"x\"", "if\"(\"", "else'a'", "in\"((\""] {
            let kinds: Vec<Kind> = texts(source).into_iter().map(|(k, _)| k).collect();
            assert_eq!(kinds, vec![Kind::Name, Kind::Str], "{source}");
        }
    }

    #[test]
    fn test_fstring_fields() {
        for source in [
            "f\"{\"(\"}\"",
            "f'{x:>{w}}'",
            "f\"{d['(']!r}\"",
            "t\"{f'{\"[\"}'}\"",
            "f\"{{(\"",
            "f\"\"\"{x  # (\n}\"\"\"",
            "f\"\"\"{x:\n}\"\"\"",
        ] {
            assert_eq!(texts(source), vec![(Kind::Str, source)], "{source}");
        }
    }

    #[test]
    fn test_strings() {
        for source in [
            "\"\"\"a \" ) '' \"\"\"",
            "'''x'' ' '''",
            "\"a\\\\\"",
            "'a\\'('",
            "\"a\\\r\nb\"",
        ] {
            assert_eq!(texts(source), vec![(Kind::Str, source)], "{source:?}");
        }
        assert_eq!(
            texts("x = \"a(\ny = 1"),
            vec![
                (Kind::Name, "x"),
                (Kind::Op, "="),
                (Kind::Error, "\"a("),
                (Kind::Newline, "\n"),
                (Kind::Name, "y"),
                (Kind::Op, "="),
                (Kind::Name, "1"),
            ]
        );
    }

    #[test]
    fn test_crlf_continuation() {
        let kinds: Vec<Kind> = texts("q = \"a\" \\\r\n    \"b\"\r\n")
            .into_iter()
            .map(|(k, _)| k)
            .collect();
        assert_eq!(
            kinds,
            vec![Kind::Name, Kind::Op, Kind::Str, Kind::Str, Kind::Newline]
        );
    }

    #[test]
    fn rarer_tokens() {
        assert_eq!(field_end(b"{a", 1, false), None);
        assert_eq!(field_end(b"{a:x", 1, true), None);
        assert_eq!(string_at(" 'x'", 0), None);
    }
}
