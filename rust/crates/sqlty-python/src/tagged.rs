//! The tagged templates of a TypeScript or JavaScript source whose tag the ESLint plugin
//! checks, such as `` sql`SELECT ...` `` or `` db.query<Row>`...` ``, found in one pass
//! over the source without parsing it.
//!
//! ```
//! use sqlty_python::tagged::{templates, Tags};
//!
//! let source = "const q = sql`SELECT id FROM users WHERE id = ${id}`;";
//! let found = templates(source, &Tags::new(["sql"]));
//! let texts: Vec<&str> = found[0].iter().map(|quasi| &source[quasi.clone()]).collect();
//! assert_eq!(texts, ["SELECT id FROM users WHERE id = ", ""]);
//! ```

use std::ops::Range;

use regex::Regex;

/// The tags of the plugin's `targets`: a name such as `sql` or `db.query`, or a `/regex/`
/// the whole name matches.
#[derive(Debug, Clone)]
pub struct Tags {
    names: Vec<String>,
    patterns: Vec<Regex>,
}

impl Tags {
    /// The tags of `targets`; a `/regex/` that does not compile matches nothing.
    pub fn new<S: AsRef<str>>(targets: impl IntoIterator<Item = S>) -> Self {
        let (mut names, mut patterns) = (Vec::new(), Vec::new());
        for tag in targets {
            let tag = tag.as_ref();
            match tag
                .strip_prefix('/')
                .and_then(|rest| rest.strip_suffix('/'))
            {
                Some(pattern) => patterns.extend(Regex::new(&format!("^(?:{pattern})$")).ok()),
                None => names.push(tag.to_string()),
            }
        }
        Self { names, patterns }
    }

    fn matches(&self, name: &str) -> bool {
        !name.is_empty()
            && (self.names.iter().any(|known| known == name)
                || self.patterns.iter().any(|pattern| pattern.is_match(name)))
    }
}

impl Default for Tags {
    fn default() -> Self {
        Self::new(["sql"])
    }
}

enum Frame {
    Template {
        tagged: bool,
        quasis: Vec<Range<usize>>,
    },
    Interpolation {
        braces: usize,
    },
}

/// The templates of `source` that `tags` match, each as the source ranges of its texts:
/// the text before its first `${`, between each `}` and the next `${`, and after the last.
/// Comments, strings and regular expression literals are skipped; a template not closed
/// before the end of the source is not one.
pub fn templates(source: &str, tags: &Tags) -> Vec<Vec<Range<usize>>> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    let mut stack: Vec<Frame> = Vec::new();
    let mut start = 0;
    let mut i = 0;
    while i < bytes.len() {
        if let Some(Frame::Template { tagged, quasis }) = stack.last_mut() {
            match bytes[i] {
                b'\\' => i += 2,
                b'`' => {
                    quasis.push(start..i);
                    if *tagged {
                        found.push(std::mem::take(quasis));
                    }
                    stack.pop();
                    i += 1;
                }
                b'$' if bytes.get(i + 1) == Some(&b'{') => {
                    quasis.push(start..i);
                    stack.push(Frame::Interpolation { braces: 0 });
                    i += 2;
                }
                _ => i += 1,
            }
            continue;
        }
        match bytes[i] {
            b'`' => {
                let tagged = tags.matches(tag_before(source, i));
                stack.push(Frame::Template {
                    tagged,
                    quasis: Vec::new(),
                });
                i += 1;
                start = i;
            }
            b'/' if bytes.get(i + 1) == Some(&b'/') => {
                i = source[i..].find('\n').map_or(bytes.len(), |end| i + end);
            }
            b'/' if bytes.get(i + 1) == Some(&b'*') => {
                i = source[i + 2..]
                    .find("*/")
                    .map_or(bytes.len(), |end| i + end + 4);
            }
            b'/' if starts_regex(bytes, i) => i = regex_end(bytes, i),
            quote @ (b'\'' | b'"') => i = string_end(bytes, i, quote),
            b'{' => {
                if let Some(Frame::Interpolation { braces }) = stack.last_mut() {
                    *braces += 1;
                }
                i += 1;
            }
            b'}' => {
                i += 1;
                if let Some(Frame::Interpolation { braces }) = stack.last_mut() {
                    if *braces == 0 {
                        stack.pop();
                        start = i;
                    } else {
                        *braces -= 1;
                    }
                }
            }
            _ => i += 1,
        }
    }
    found
}

fn string_end(bytes: &[u8], at: usize, quote: u8) -> usize {
    let mut i = at + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 2,
            b'\n' => return i,
            byte if byte == quote => return i + 1,
            _ => i += 1,
        }
    }
    bytes.len()
}

fn starts_regex(bytes: &[u8], at: usize) -> bool {
    let end = trimmed_end(bytes, at);
    let word = bytes[..end]
        .iter()
        .rposition(|byte| !(byte.is_ascii_alphanumeric() || matches!(byte, b'_' | b'$')))
        .map_or(0, |i| i + 1);
    let keyword = &bytes[word..end];
    end == 0
        || b"(,=:[!&|?{};+-*%>~^".contains(&bytes[end - 1])
        || [
            &b"return"[..],
            b"typeof",
            b"case",
            b"do",
            b"else",
            b"in",
            b"of",
            b"void",
            b"yield",
        ]
        .contains(&keyword)
}

fn regex_end(bytes: &[u8], at: usize) -> usize {
    let mut class = false;
    let mut i = at + 1;
    while i < bytes.len() {
        match bytes[i] {
            b'\\' => i += 1,
            b'\n' => return i,
            b'[' => class = true,
            b']' => class = false,
            b'/' if !class => return i + 1,
            _ => {}
        }
        i += 1;
    }
    bytes.len()
}

fn tag_before(source: &str, backtick: usize) -> &str {
    let bytes = source.as_bytes();
    let mut end = trimmed_end(bytes, backtick);
    if end > 0 && bytes[end - 1] == b'>' && bytes.get(end.wrapping_sub(2)) != Some(&b'=') {
        let Some(opening) = type_arguments_start(bytes, end) else {
            return "";
        };
        end = trimmed_end(bytes, opening);
    }
    let start = (0..end)
        .rev()
        .find(|&i| !(bytes[i].is_ascii_alphanumeric() || matches!(bytes[i], b'_' | b'$' | b'.')))
        .map_or(0, |i| i + 1);
    let name = &source[start..end];
    let first = name.bytes().next();
    if first.is_none_or(|byte| byte.is_ascii_digit() || byte == b'.') || name.ends_with('.') {
        return "";
    }
    name
}

fn type_arguments_start(bytes: &[u8], end: usize) -> Option<usize> {
    let (mut angles, mut nested) = (0usize, 0usize);
    for i in (0..end).rev() {
        match bytes[i] {
            b'>' if i == 0 || bytes[i - 1] != b'=' => angles += 1,
            b'<' => {
                angles = angles.checked_sub(1)?;
                if angles == 0 {
                    return Some(i);
                }
            }
            b'}' | b')' | b']' => nested += 1,
            b'{' | b'(' | b'[' => nested = nested.checked_sub(1)?,
            b';' | b'`' if nested == 0 => return None,
            _ => {}
        }
    }
    None
}

fn trimmed_end(bytes: &[u8], end: usize) -> usize {
    bytes[..end]
        .iter()
        .rposition(|byte| !byte.is_ascii_whitespace())
        .map_or(0, |i| i + 1)
}

pub(crate) fn cook(raw: &str, mut piece: impl FnMut(&str, Range<usize>)) {
    let mut at = 0;
    while let Some(found) = raw[at..].find('\\') {
        let escape = at + found;
        piece(&raw[at..escape], at..escape);
        let (value, end) = escaped(raw, escape);
        piece(&value, escape..end);
        at = end;
    }
    piece(&raw[at..], at..raw.len());
}

fn escaped(raw: &str, at: usize) -> (String, usize) {
    let rest = &raw[at + 1..];
    let Some(next) = rest.chars().next() else {
        return (String::new(), raw.len());
    };
    let simple = match next {
        'n' => Some("\n"),
        't' => Some("\t"),
        'r' => Some("\r"),
        'b' => Some("\u{8}"),
        'f' => Some("\u{c}"),
        'v' => Some("\u{b}"),
        '0' => Some("\0"),
        '\n' | '\u{2028}' | '\u{2029}' => Some(""),
        '\r' => {
            let end = at + 2 + usize::from(rest[1..].starts_with('\n'));
            return (String::new(), end);
        }
        _ => None,
    };
    let after = at + 1 + next.len_utf8();
    if let Some(value) = simple {
        return (value.to_string(), after);
    }
    let hex = match next {
        'x' => rest.get(1..3).map(|digits| (digits, at + 4)),
        'u' if rest[1..].starts_with('{') => rest[2..]
            .find('}')
            .map(|close| (&rest[2..2 + close], at + 4 + close)),
        'u' => rest.get(1..5).map(|digits| (digits, at + 6)),
        _ => None,
    };
    let code = hex.and_then(|(digits, end)| {
        if !digits.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            return None;
        }
        let value = u32::from_str_radix(digits, 16).ok()?;
        Some((char::from_u32(value)?, end))
    });
    match code {
        Some((value, end)) => (value.to_string(), end),
        None => (next.to_string(), after),
    }
}
