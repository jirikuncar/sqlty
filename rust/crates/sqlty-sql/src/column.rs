use std::sync::Arc;

use crate::json::JsonShape;
use crate::values;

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
    /// The shape of the JSON value the column holds, when the query spells it out.
    pub json: Option<JsonShape>,
    /// Whether MySQL computes the value, so it may arrive as another type than `sql_type`: an
    /// integer as a `BIGINT`, a `SET` as text.
    pub computed: bool,
    pub(crate) values: Option<Arc<[values::Value]>>,
    pub(crate) null: bool,
}

impl Column {
    pub(crate) fn unknown(name: &str) -> Self {
        Column {
            name: name.to_string(),
            python_type: None,
            sql_type: None,
            nullability: Nullability::Unknown,
            json: None,
            computed: false,
            values: None,
            null: false,
        }
    }

    pub(crate) fn nullable(&self) -> bool {
        self.nullability == Nullability::Nullable
    }

    pub(crate) fn is_unknown_star(&self) -> bool {
        self.name == "*" && self.python_type.is_none()
    }
}
