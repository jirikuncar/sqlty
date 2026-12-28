//! Settings every pass shares, parsed once at the boundary.

use sqlty_sql::analyzer::SchemaData;
pub use sqlty_sql::{Dialect, UnknownDialect};

use crate::checker::rename;
use crate::rules::RuleConfigError;
use std::str::FromStr;

/// A setting the caller passed that sqlty does not support.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    /// The `import-style` setting is not one of the supported spellings.
    #[error("Unsupported import-style: '{0}'")]
    ImportStyle(String),
    /// A rule or severity override is not known.
    #[error(transparent)]
    Rules(#[from] RuleConfigError),
    /// The dialect is not one sqlty knows.
    #[error(transparent)]
    Dialect(#[from] UnknownDialect),
    /// The `query-format` setting is not one of [`Format::NAMES`].
    #[error("unknown query-format '{0}'; expected one of: auto, aiosql, sqlc, pugsql, file")]
    QueryFormat(String),
}

/// What check, rewrite and fix are told besides the source.
#[derive(Clone)]
pub struct Options<'a> {
    /// The dialect queries are parsed with.
    pub dialect: Dialect,
    /// The schema queries are read against, when there is one.
    pub schema: Option<&'a SchemaData>,
    /// How the `SQL` wrapper is imported and spelled.
    pub style: ImportStyle,
    /// Wrap row-returning queries of unknown row type as `SQL[UNTYPED]`.
    pub untyped: bool,
    /// The types of `schema` that the module defines, by the path the schema names and the name
    /// the module gives them.
    pub own: Vec<(String, String)>,
}

impl<'a> Options<'a> {
    /// Parse the settings a host passes as strings: `dialect` and `import_style` are validated
    /// here, once.
    pub fn new(
        dialect: &str,
        schema: Option<&'a SchemaData>,
        import_style: Option<&str>,
        untyped: bool,
    ) -> Result<Self, ConfigError> {
        Ok(Self {
            dialect: dialect.parse()?,
            schema,
            style: ImportStyle::parse(import_style)?,
            untyped,
            own: Vec::new(),
        })
    }

    pub(crate) fn local(&self, row_type: String) -> String {
        if self.own.is_empty() {
            return row_type;
        }
        rename(&row_type, |name| {
            let (_, local) = self.own.iter().find(|(path, _)| path == name)?;
            Some(local.clone())
        })
    }
}

pub(crate) fn may_wrap(text: &str, import_line: &str) -> bool {
    let name = import_line
        .trim()
        .strip_prefix("from sqlty import SQL as ")
        .map_or("SQL", str::trim);
    text.contains(name)
}

/// How a `.sql` file names its queries (`query-format`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Format {
    /// The format of each file's first header; `File` when it has none.
    Auto,
    /// `-- name: get-user^`.
    Aiosql,
    /// `-- name: GetUser :one`.
    Sqlc,
    /// `-- :name get_user :one`.
    Pugsql,
    /// `/* @name GetUser */`.
    Pgtyped,
    /// No header: one query, named after the file.
    File,
}

impl Format {
    /// The `query-format` values.
    pub const NAMES: [&'static str; 6] = sqlty_config::QUERY_FORMATS;
}

impl FromStr for Format {
    type Err = ();

    fn from_str(name: &str) -> Result<Self, ()> {
        Ok(match name {
            "auto" => Format::Auto,
            "aiosql" => Format::Aiosql,
            "sqlc" => Format::Sqlc,
            "pugsql" => Format::Pugsql,
            "pgtyped" => Format::Pgtyped,
            "file" => Format::File,
            _ => return Err(()),
        })
    }
}

/// The `row-style` setting: what a row of a query is written as.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum RowStyle {
    /// `SQL[tuple[...]]`, the default.
    #[default]
    Tuple,
    /// A `typing.NamedTuple` class.
    NamedTuple,
    /// A `typing.TypedDict` class.
    TypedDict,
    /// A `@dataclasses.dataclass` class.
    Dataclass,
    /// A `pydantic.BaseModel` class.
    Pydantic,
}

impl RowStyle {
    /// The values `row-style` takes.
    pub const NAMES: [&str; 5] = sqlty_config::ROW_STYLES;

    /// The style a `row-style` value names.
    pub fn parse(name: &str) -> Option<Self> {
        Some(match name {
            "tuple" => Self::Tuple,
            "namedtuple" => Self::NamedTuple,
            "typeddict" => Self::TypedDict,
            "dataclass" => Self::Dataclass,
            "pydantic" => Self::Pydantic,
            _ => return None,
        })
    }

    /// The `row-style` value that names this style.
    pub fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

/// Parsed `import-style`: the import line to inject and the `[T](...)` wrapper prefix.
///
/// `from sqlty import SQL` -> `SQL`, `from sqlty import SQL as Q` -> `Q`,
/// `import sqlty` -> `sqlty.SQL`, `import sqlty as sy` -> `sy.SQL`.
#[derive(Clone)]
pub struct ImportStyle {
    /// The import statement `rewrite` adds (and `strip` removes).
    pub import_line: String,
    /// The name the wrapper is called by in the source, such as `SQL` or `sqlty.SQL`.
    pub wrapper_name: String,
}

impl Default for ImportStyle {
    fn default() -> Self {
        ImportStyle {
            import_line: "from sqlty import SQL".to_string(),
            wrapper_name: "SQL".to_string(),
        }
    }
}

impl ImportStyle {
    /// Read the `import-style` setting; `None` or empty is `from sqlty import SQL`.
    pub fn parse(style: Option<&str>) -> Result<Self, ConfigError> {
        let Some(style) = style.map(str::trim).filter(|style| !style.is_empty()) else {
            return Ok(Self::default());
        };
        let (import, alias) = match style.split_once(" as ") {
            Some((import, alias)) => (import, Some(alias.trim())),
            None => (style, None),
        };
        let wrapper_name = match (import, alias) {
            ("from sqlty import SQL", None) => "SQL".to_string(),
            ("from sqlty import SQL", Some(alias)) => alias.to_string(),
            ("import sqlty", None) => "sqlty.SQL".to_string(),
            ("import sqlty", Some(alias)) => format!("{alias}.SQL"),
            _ => return Err(ConfigError::ImportStyle(style.to_string())),
        };
        Ok(ImportStyle {
            import_line: style.to_string(),
            wrapper_name,
        })
    }

    pub(crate) fn untyped_name(&self) -> String {
        match self.wrapper_name.rsplit_once('.') {
            Some((module, _)) => format!("{module}.UNTYPED"),
            None => "UNTYPED".to_string(),
        }
    }

    pub(crate) fn template_name(&self) -> String {
        template_wrapper(&self.wrapper_name)
    }

    pub(crate) fn template_import(&self) -> Option<&'static str> {
        (!self.wrapper_name.contains('.')).then_some("from sqlty import SQLTemplate")
    }

    pub(crate) fn untyped_import(&self) -> Option<&'static str> {
        (!self.wrapper_name.contains('.')).then_some("from sqlty import UNTYPED")
    }

    pub(crate) fn no_params_import(&self) -> Option<&'static str> {
        (!self.wrapper_name.contains('.')).then_some("from sqlty import NoParams")
    }
}

pub(crate) fn template_wrapper(wrapper: &str) -> String {
    match wrapper.rsplit_once('.') {
        Some((module, _)) => format!("{module}.SQLTemplate"),
        None => "SQLTemplate".to_string(),
    }
}
