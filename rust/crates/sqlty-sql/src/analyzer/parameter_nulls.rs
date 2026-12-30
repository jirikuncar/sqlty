use super::context::Analyzer;
use super::nullability::{all_nullable, any_nullable};
use crate::column::Nullability;

#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) enum Parameters {
    #[default]
    Nullable,
    Undecided,
}

impl Analyzer<'_> {
    pub(super) fn null_over(&self, value: impl FnOnce() -> Nullability) -> Nullability {
        match self.parameters {
            Parameters::Undecided if value() == Nullability::Unknown => Nullability::Unknown,
            _ => Nullability::Nullable,
        }
    }

    pub(super) fn non_null_over(
        &self,
        values: impl IntoIterator<Item = Nullability>,
    ) -> Nullability {
        let undecided = self.parameters == Parameters::Undecided
            && any_nullable(values) == Nullability::Unknown;
        match undecided {
            true => Nullability::Unknown,
            false => Nullability::NonNull,
        }
    }

    pub(super) fn first_non_null(
        &self,
        values: impl IntoIterator<Item = Nullability>,
    ) -> Nullability {
        if self.parameters == Parameters::Nullable {
            return all_nullable(values);
        }
        let values: Vec<_> = values.into_iter().collect();
        match values.contains(&Nullability::Unknown) {
            true => Nullability::Unknown,
            false => all_nullable(values),
        }
    }

    pub(super) fn untyped_over(
        &self,
        values: impl IntoIterator<Item = Nullability>,
    ) -> Nullability {
        match self.parameters {
            Parameters::Nullable => Nullability::Unknown,
            Parameters::Undecided => any_nullable(values),
        }
    }
}
