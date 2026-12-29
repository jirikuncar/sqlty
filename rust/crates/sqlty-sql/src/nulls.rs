use crate::column::Nullability;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Origin {
    Nobody,
    Parameter,
    #[default]
    Undecided,
    Query,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Nulls {
    pub(crate) row: Nullability,
    pub(crate) null: Origin,
    pub(crate) value: Origin,
}

impl Nulls {
    pub(crate) const UNKNOWN: Self =
        Self::of(Nullability::Unknown, Origin::Undecided, Origin::Undecided);
    pub(crate) const NON_NULL: Self =
        Self::of(Nullability::NonNull, Origin::Nobody, Origin::Nobody);
    pub(crate) const NULL: Self = Self::of(Nullability::Nullable, Origin::Query, Origin::Nobody);
    pub(crate) const NULLABLE: Self = Self::of(Nullability::Nullable, Origin::Query, Origin::Query);

    const fn of(row: Nullability, null: Origin, value: Origin) -> Self {
        Nulls { row, null, value }
    }

    pub(crate) fn declared(not_null: bool) -> Self {
        match not_null {
            true => Self::NULLABLE.narrowed(),
            false => Self::NULLABLE,
        }
    }

    pub(crate) const fn parameter(row: Nullability) -> Self {
        let null = match row {
            Nullability::NonNull => Origin::Nobody,
            _ => Origin::Parameter,
        };
        Self::of(row, null, Origin::Parameter)
    }

    pub(crate) fn is_non_null(self) -> bool {
        self.row == Nullability::NonNull
    }

    pub(crate) fn narrowed(self) -> Self {
        Self::of(Nullability::NonNull, Origin::Nobody, self.value)
    }

    pub(crate) fn undecided(self) -> Self {
        Self::of(Nullability::Unknown, Origin::Undecided, self.value)
    }

    pub(crate) fn may_miss(self) -> Self {
        let missed = match self.value {
            Origin::Nobody => Origin::Query,
            by => by,
        };
        Self::of(Nullability::Nullable, self.null.max(missed), self.value)
    }
}

pub(crate) fn any_nullable(parts: impl IntoIterator<Item = Nulls>) -> Nulls {
    parts.into_iter().fold(Nulls::NON_NULL, |all, part| {
        let row = match (all.row, part.row) {
            (Nullability::Nullable, _) | (_, Nullability::Nullable) => Nullability::Nullable,
            (Nullability::NonNull, row) => row,
            (row, _) => row,
        };
        Nulls::of(row, all.null.max(part.null), all.value.max(part.value))
    })
}

pub(crate) fn all_nullable(parts: impl IntoIterator<Item = Nulls>) -> Nulls {
    parts.into_iter().fold(Nulls::NULL, |all, part| {
        let row = match (all.row, part.row) {
            (Nullability::NonNull, _) | (_, Nullability::NonNull) => Nullability::NonNull,
            (Nullability::Nullable, row) => row,
            (row, _) => row,
        };
        Nulls::of(row, all.null.min(part.null), all.value.max(part.value))
    })
}
