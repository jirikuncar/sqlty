use crate::analyzer::ColumnType;
use crate::json::JsonShape;
pub(crate) use crate::nulls::{all_nullable, any_nullable, Nulls, Origin};
use crate::values::ValueSet;

pub(crate) const MAX_COLUMNS: usize = 4096;

/// Whether a column can be NULL.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Nullability {
    /// NULL can occur.
    Nullable,
    /// NULL cannot occur.
    NonNull,
    /// Not known: treated as non-null when typing a row.
    #[default]
    Unknown,
}

impl Nullability {
    pub(crate) fn declared(not_null: bool) -> Self {
        if not_null {
            Nullability::NonNull
        } else {
            Nullability::Nullable
        }
    }
}

/// A result column: name, Python type and SQL type; unknown types are `None`.
///
/// `nullability` is kept next to the type, never inside it. Callers decide whether to
/// spell it (see [`Column::display_type`]); only [`Nullability::Nullable`] makes a type optional.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Column {
    /// The result column's name, as PostgreSQL names it (`?column?` for an unnamed expression).
    pub name: String,
    /// The Python type, e.g. `int` or `list[str]`; `None` when it is not known.
    pub python_type: Option<String>,
    /// The canonical SQL type, e.g. `BIGINT`; `None` for a constant or an unknown type.
    pub sql_type: Option<String>,
    /// Whether the column can be NULL.
    pub nullability: Nullability,
    pub(crate) null_from: Origin,
    pub(crate) value_from: Origin,
    /// The shape of the JSON value the column holds, when the query spells it out.
    pub json: Option<JsonShape>,
    pub(crate) values: Option<ValueSet>,
    pub(crate) null: bool,
    pub(crate) untyped_null: bool,
    pub(crate) constant: Option<&'static str>,
}

impl Column {
    pub(crate) fn unknown(name: &str) -> Self {
        let unknown = Nulls::UNKNOWN;
        Column {
            name: name.to_string(),
            python_type: None,
            sql_type: None,
            nullability: unknown.row,
            null_from: unknown.null,
            value_from: unknown.value,
            json: None,
            values: None,
            null: false,
            untyped_null: false,
            constant: None,
        }
    }

    /// The SQL type a host derives its own type from: `sql_type`, or for a constant the server
    /// types by its use, the type of its value.
    pub fn sql(&self) -> Option<ColumnType<'_>> {
        self.sql_type
            .as_deref()
            .or(self.constant)
            .map(ColumnType::new)
    }

    pub(crate) fn nulls(&self) -> Nulls {
        Nulls {
            row: self.nullability,
            null: self.null_from,
            value: self.value_from,
        }
    }

    pub(crate) fn set_nulls(&mut self, nulls: Nulls) {
        self.nullability = nulls.row;
        self.null_from = nulls.null;
        self.value_from = nulls.value;
    }

    pub(crate) fn nullable(&self) -> bool {
        self.nullability == Nullability::Nullable
    }

    pub(crate) fn is_unknown_star(&self) -> bool {
        self.name == "*" && self.python_type.is_none()
    }
}
