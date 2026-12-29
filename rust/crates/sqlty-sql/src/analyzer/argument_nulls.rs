use super::context::Analyzer;
use super::sources::Scope;
use crate::column::{any_nullable, Nulls, Origin};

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

    pub(super) fn missing_row(&self, scope: &Scope) -> Nulls {
        let from_parameters = scope.iter().all(|source| {
            let columns = (source.table.named()).and_then(|table| self.virtual_columns(table));
            columns.is_some_and(|columns| {
                (columns.iter()).all(|column| column.value_from == Origin::Parameter)
            })
        });
        match from_parameters {
            true => Nulls::NON_NULL,
            false => Nulls::NULLABLE,
        }
    }

    fn unbound(&self, value: impl FnOnce() -> Nulls) -> Nulls {
        let before = self.param_nulls.get();
        let nulls = value();
        self.param_nulls.set(before);
        nulls
    }
}
