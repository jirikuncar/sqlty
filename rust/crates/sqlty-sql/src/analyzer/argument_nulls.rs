use super::context::Analyzer;
use crate::column::{any_nullable, Nulls};

impl Analyzer<'_> {
    pub(super) fn null_over(
        &self,
        value: impl FnOnce() -> Nulls,
        others: impl FnOnce() -> Nulls,
    ) -> Nulls {
        self.unbound(|| any_nullable([value().may_miss(), others()]))
    }

    pub(super) fn non_null_over(&self, value: impl FnOnce() -> Nulls) -> Nulls {
        self.unbound(value).narrowed()
    }

    fn unbound(&self, value: impl FnOnce() -> Nulls) -> Nulls {
        let before = self.param_nulls.get();
        let nulls = value();
        self.param_nulls.set(before);
        nulls
    }
}
