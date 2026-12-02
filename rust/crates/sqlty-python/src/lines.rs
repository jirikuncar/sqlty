pub(crate) struct LineIndex(crate::scopes::Lines);

impl LineIndex {
    pub(crate) fn new(source: &str) -> Self {
        Self(crate::scopes::Lines::new(source))
    }

    pub(crate) fn line_at(&self, pos: usize) -> usize {
        self.0.line(pos)
    }
}
