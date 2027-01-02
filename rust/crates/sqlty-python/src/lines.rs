//! Line numbers of byte offsets, one numbering for diagnostics, ignore comments and positions.

use std::ops::Range;

/// 1-based line numbers of byte offsets, counting `\n`, `\r\n` and `\r` as `ast` does.
pub struct Lines(Vec<usize>);

impl Lines {
    /// The line starts of `source`.
    pub fn new(source: &str) -> Self {
        Self::first(source, usize::MAX)
    }

    /// The starts of the first `count` lines of `source`, reading no further.
    pub fn first(source: &str, count: usize) -> Self {
        let bytes = source.as_bytes();
        let mut starts = Vec::with_capacity(count.min(source.len() / 32 + 4));
        starts.push(0);
        for at in memchr::memchr2_iter(b'\n', b'\r', bytes) {
            if starts.len() >= count {
                break;
            }
            if bytes[at] == b'\n' || bytes.get(at + 1) != Some(&b'\n') {
                starts.push(at + 1);
            }
        }
        Self(starts)
    }

    /// The offsets each line starts at, the first `0`.
    pub fn into_starts(self) -> Vec<usize> {
        self.0
    }

    /// Each line of `text` as a 1-based number and its byte range, line end included.
    pub fn rows<'a>(&'a self, text: &'a str) -> impl Iterator<Item = (usize, Range<usize>)> + 'a {
        let ends = self.0[1..]
            .iter()
            .copied()
            .chain(std::iter::once(text.len()));
        self.0
            .iter()
            .copied()
            .zip(ends)
            .zip(1..)
            .map(|((start, end), line)| (line, start..end))
    }

    /// The line `offset` is on.
    pub fn line(&self, offset: usize) -> usize {
        self.0.partition_point(|&start| start <= offset)
    }

    /// The offset of the start of the 1-based `line`, or `len` for line 0 or past the last one.
    pub fn start(&self, line: usize, len: usize) -> usize {
        self.0.get(line.wrapping_sub(1)).copied().unwrap_or(len)
    }
}
