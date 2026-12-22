use lsp_types::{Position, PositionEncodingKind, Range, TextEdit};
use sqlty_python::lines::Lines;
use sqlty_python::utf16::Utf16;

/// Positions of byte offsets in a text, counted in the client's encoding: UTF-8 bytes or
/// UTF-16 code units.
pub struct LineIndex<'a> {
    text: &'a str,
    starts: Vec<usize>,
    utf8: bool,
    units: Utf16,
}

impl<'a> LineIndex<'a> {
    /// The lines of `text`.
    pub fn new(text: &'a str, encoding: &PositionEncodingKind) -> Self {
        let starts = Lines::new(text).into_starts();
        Self {
            text,
            starts,
            utf8: *encoding == PositionEncodingKind::UTF8,
            units: Utf16::new(text),
        }
    }

    /// The text indexed.
    pub fn text(&self) -> &'a str {
        self.text
    }

    /// The position of the byte `offset`, or of the character boundary before it.
    pub fn position(&self, offset: usize) -> Position {
        let offset = self.boundary(offset.min(self.text.len()));
        let line = self.starts.partition_point(|&start| start <= offset) - 1;
        let start = self.starts[line];
        let character = if self.utf8 {
            offset - start
        } else {
            self.units.at(offset) - self.units.at(start)
        };
        Position::new(count(line), count(character))
    }

    /// The positions of the bytes `start..end`.
    pub fn range(&self, start: usize, end: usize) -> Range {
        Range::new(self.position(start), self.position(end))
    }

    /// The byte at `position`; past a line's end, the end of that line.
    pub fn offset(&self, position: Position) -> usize {
        offset(self.text, &self.starts, position, self.utf8)
    }

    fn boundary(&self, mut offset: usize) -> usize {
        while !self.text.is_char_boundary(offset) {
            offset -= 1;
        }
        offset
    }
}

/// The bytes of `range` in `text`, as [`LineIndex::offset`] counts them, reading `text` only
/// up to the line after the range.
pub fn span(text: &str, range: Range, encoding: &PositionEncodingKind) -> (usize, usize) {
    let lines = range.start.line.max(range.end.line) as usize + 2;
    let starts = Lines::first(text, lines).into_starts();
    let utf8 = *encoding == PositionEncodingKind::UTF8;
    (
        offset(text, &starts, range.start, utf8),
        offset(text, &starts, range.end, utf8),
    )
}

fn offset(text: &str, starts: &[usize], position: Position, utf8: bool) -> usize {
    let Some(&start) = starts.get(position.line as usize) else {
        return text.len();
    };
    let next = starts
        .get(position.line as usize + 1)
        .map_or(text.len(), |&next| next);
    let line = text[start..next].trim_end_matches(['\n', '\r']);
    let mut units = 0;
    for (at, ch) in line.char_indices() {
        if units >= position.character as usize {
            return start + at;
        }
        units += if utf8 { ch.len_utf8() } else { ch.len_utf16() };
    }
    start + line.len()
}

/// The one edit that turns `old` into `new`, keeping their common prefix and suffix;
/// `None` when they are equal.
pub fn diff(old: &str, new: &str, index: &LineIndex<'_>) -> Option<TextEdit> {
    if old == new {
        return None;
    }
    let prefix = old
        .char_indices()
        .zip(new.chars())
        .find(|((_, a), b)| a != b)
        .map_or(old.len().min(new.len()), |((at, _), _)| at);
    let suffix = old[prefix..]
        .chars()
        .rev()
        .zip(new[prefix..].chars().rev())
        .take_while(|(a, b)| a == b)
        .map(|(ch, _)| ch.len_utf8())
        .sum::<usize>();
    Some(TextEdit::new(
        index.range(prefix, old.len() - suffix),
        new[prefix..new.len() - suffix].to_string(),
    ))
}

fn count(n: usize) -> u32 {
    u32::try_from(n).unwrap_or(u32::MAX)
}
