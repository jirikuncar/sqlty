use std::borrow::Cow;
use std::ops::Range;

pub(crate) fn extract_string_content(literal: &str) -> &str {
    let literal = literal.trim_start_matches(['u', 'U']);
    let quote = if literal.starts_with("\"\"\"") || literal.starts_with("'''") {
        3
    } else {
        1
    };
    &literal[quote..literal.len() - quote]
}

const LINE_BREAKS: [&str; 4] = ["\\r\\n", "\\n", "\r\n", "\n"];

pub(crate) fn after_marker(content: &str) -> Option<&str> {
    let content = content.trim_start();
    if let Some(rest) = content.strip_prefix("--sql") {
        return Some(rest);
    }
    let rest = content.strip_prefix("-- sql")?;
    ends_marker_line(rest).then_some(rest)
}

pub(crate) fn ends_marker_line(rest: &str) -> bool {
    let Some(end) = LINE_BREAKS.iter().filter_map(|lb| rest.find(lb)).min() else {
        return false;
    };
    let line = &rest[..end];
    let text = line.trim_start_matches([' ', '\t']);
    text.trim_end().is_empty()
        || (text.len() < line.len() && (text.starts_with("--") || text.starts_with("sqlty:")))
}

pub(crate) fn starts_with_line_break(text: &str) -> bool {
    LINE_BREAKS.iter().any(|lb| text.starts_with(lb))
}

pub(crate) fn strip_line_break(text: &str) -> Option<&str> {
    LINE_BREAKS.iter().find_map(|lb| text.strip_prefix(lb))
}

pub(crate) fn is_sqlty_managed(content: &str) -> bool {
    let Some(rest) = after_marker(content) else {
        return false;
    };
    rest.is_empty() || starts_with_line_break(rest) || rest.starts_with([' ', '\t'])
}

pub(crate) fn marked_query(sql_content: &str) -> Option<String> {
    let decoded = decode_escapes(sql_content);
    Some(format!("--sql{}", after_marker(&decoded)?))
}

pub(crate) fn decode_escapes(text: &str) -> Cow<'_, str> {
    if !text.contains('\\') {
        return Cow::Borrowed(text);
    }
    let mut out = String::with_capacity(text.len());
    escapes(text, |piece, _| out.push_str(piece));
    Cow::Owned(out)
}

pub(crate) struct Decoded {
    pub(crate) text: String,
    pieces: Vec<(Range<usize>, Range<usize>)>,
    written: usize,
}

impl Decoded {
    pub(crate) fn of(text: &str) -> Self {
        let (mut decoded, mut pieces) = (String::with_capacity(text.len()), Vec::new());
        escapes(text, |piece, written: Range<usize>| {
            let start = decoded.len();
            decoded.push_str(piece);
            pieces.push((start..decoded.len(), written));
        });
        Decoded {
            text: decoded,
            pieces,
            written: text.len(),
        }
    }

    pub(crate) fn written(&self, at: usize, end: bool) -> usize {
        let before = |piece: &Range<usize>| piece.end < at || (!end && piece.end == at);
        let nth = self.pieces.partition_point(|(piece, _)| before(piece));
        let found = self.pieces.get(nth);
        found.filter(|(piece, _)| !end || piece.start < at).map_or(
            self.written,
            |(piece, written)| match (written.len() == piece.len(), end) {
                (true, _) => written.start + at - piece.start,
                (false, false) => written.start,
                (false, true) => written.end,
            },
        )
    }
}

pub(crate) fn escapes(text: &str, mut piece: impl FnMut(&str, Range<usize>)) {
    let mut rest = text;
    let position = |rest: &str| text.len() - rest.len();
    while let Some((at, next)) = rest
        .find('\\')
        .and_then(|at| Some((at, rest[at + 1..].chars().next()?)))
    {
        let start = position(rest);
        piece(&rest[..at], start..start + at);
        let from = start + at;
        let escape = &rest[at + 1..];
        if next == '\r' {
            rest = escape[1..].strip_prefix('\n').unwrap_or(&escape[1..]);
            piece("", from..position(rest));
            continue;
        }
        let simple = match next {
            '\n' => Some(""),
            '\\' => Some("\\"),
            '\'' => Some("'"),
            '"' => Some("\""),
            'a' => Some("\u{7}"),
            'b' => Some("\u{8}"),
            'f' => Some("\u{c}"),
            'n' => Some("\n"),
            'r' => Some("\r"),
            't' => Some("\t"),
            'v' => Some("\u{b}"),
            _ => None,
        };
        if let Some(value) = simple {
            rest = &escape[next.len_utf8()..];
            piece(value, from..position(rest));
            continue;
        }
        let (digits, radix) = match next {
            'x' => (2, 16),
            'u' => (4, 16),
            'U' => (8, 16),
            '0'..='7' => (
                escape
                    .bytes()
                    .take(3)
                    .take_while(|b| (b'0'..=b'7').contains(b))
                    .count(),
                8,
            ),
            _ => (0, 0),
        };
        let skip = usize::from(radix == 16);
        let (code, used) = match named(escape) {
            Some((ch, used)) => (Some(ch), used),
            _ => (
                escape
                    .get(skip..skip + digits)
                    .filter(|_| digits > 0)
                    .and_then(|code| u32::from_str_radix(code, radix).ok())
                    .and_then(char::from_u32),
                skip + digits,
            ),
        };
        match code {
            Some(ch) => {
                rest = &escape[used..];
                piece(ch.encode_utf8(&mut [0; 4]), from..position(rest));
            }
            None => {
                piece("\\", from..from + 1);
                rest = escape;
            }
        }
    }
    piece(rest, position(rest)..text.len());
}

fn named(escape: &str) -> Option<(char, usize)> {
    const LONGEST: usize = 128;
    let name = escape.strip_prefix("N{")?;
    let window = &name.as_bytes()[..name.len().min(LONGEST)];
    let close = window.iter().position(|&b| b == b'}')?;
    Some((unicode_names2::character(&name[..close])?, close + 3))
}
