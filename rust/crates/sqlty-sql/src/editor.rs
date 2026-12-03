use crate::column::Nullability;

pub(crate) const PLACEHOLDER: &str = "__sqlty_cursor__";

/// What a completion inserts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateKind {
    /// A schema table.
    Table,
    /// A schema view.
    View,
    /// A CTE of the query.
    Cte,
    /// A column of a relation in scope.
    Column,
    /// A table a foreign key links to one in scope, with the `ON` clause that joins them.
    Join,
    /// A function: one the schema defines, or a built-in of the dialect.
    Function,
    /// A keyword or a clause skeleton, whose detail is the snippet it inserts.
    Keyword,
    /// A result column an `ORDER BY` or `GROUP BY` key names by alias or position, whose
    /// detail is its select item.
    Result,
    /// A string the compared or written column holds: an enum label or a `CHECK` constant.
    Value,
}

/// One completion.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Candidate {
    /// What to insert: the name as SQL writes it, quoted when it must be.
    pub label: String,
    /// What it is.
    pub kind: CandidateKind,
    /// A relation's or a function's schema, the alias or table a column belongs to, a
    /// built-in function's first overload, or a keyword's snippet in LSP syntax.
    pub detail: Option<String>,
    /// A column's SQL type, when known.
    pub sql_type: Option<String>,
    /// Whether a column can be NULL, when known.
    pub nullable: Option<bool>,
    /// What the schema's `COMMENT` says of a table, view or column.
    pub description: Option<String>,
}

impl Candidate {
    pub(crate) fn described(mut self, description: Option<&str>) -> Self {
        self.description = description.map(str::to_string);
        self
    }

    pub(crate) fn column(
        label: &str,
        source: &str,
        sql_type: Option<&str>,
        nullability: Nullability,
    ) -> Self {
        Candidate {
            label: label.to_string(),
            kind: CandidateKind::Column,
            detail: (!source.is_empty()).then(|| source.to_string()),
            sql_type: sql_type.map(str::to_string),
            nullable: match nullability {
                Nullability::Nullable => Some(true),
                Nullability::NonNull => Some(false),
                Nullability::Unknown => None,
            },
            description: None,
        }
    }
}

/// How to color a token.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Highlight {
    /// `SELECT`, `FROM`, `NULL`, ...
    Keyword,
    /// `count` in `count(*)`, `now` in `pg_catalog.now()`.
    Function {
        /// A schema is loaded and does not define it.
        builtin: bool,
    },
    /// A quoted string.
    String,
    /// A number.
    Number,
    /// `-- ...` or `/* ... */`.
    Comment,
    /// `=`, `::`, `->>`, `*`, ...
    Operator,
    /// `$1`, `?`, `:name`, `%s`, `%(name)s`.
    Parameter,
    /// A schema table.
    Table,
    /// A schema view.
    View,
    /// The schema that qualifies a table: `public` in `public.users`.
    Schema,
    /// An alias or a CTE.
    Variable {
        /// Where the query defines it.
        declaration: bool,
    },
    /// A column.
    Column {
        /// The project deprecates it.
        deprecated: bool,
    },
    /// A cast's type: `int` in `x::int` or `CAST(x AS int)`, each word of
    /// `double precision`.
    Type {
        /// A schema is loaded and does not define it.
        builtin: bool,
    },
    /// A string a column of known values is compared with or set to, and holds: `'paid'`
    /// in `status = 'paid'`, for an enum or a `CHECK (status IN (...))`.
    EnumMember,
}

impl Highlight {
    /// The LSP semantic token type: `keyword`, `function`, `class` for a table, `interface`
    /// for a view, `namespace` for a schema, `variable` for an alias or CTE, `property` for
    /// a column, `type`, ...
    pub fn token_type(self) -> &'static str {
        match self {
            Highlight::Keyword => "keyword",
            Highlight::Function { .. } => "function",
            Highlight::String => "string",
            Highlight::Number => "number",
            Highlight::Comment => "comment",
            Highlight::Operator => "operator",
            Highlight::Parameter => "parameter",
            Highlight::Table => "class",
            Highlight::View => "interface",
            Highlight::Schema => "namespace",
            Highlight::Variable { .. } => "variable",
            Highlight::Column { .. } => "property",
            Highlight::Type { .. } => "type",
            Highlight::EnumMember => "enumMember",
        }
    }

    /// The LSP semantic token modifiers: `declaration`, `defaultLibrary` or `deprecated`.
    pub fn modifiers(self) -> &'static [&'static str] {
        match self {
            Highlight::Function { builtin: true } | Highlight::Type { builtin: true } => {
                &["defaultLibrary"]
            }
            Highlight::Variable { declaration: true } => &["declaration"],
            Highlight::Column { deprecated: true } => &["deprecated"],
            _ => &[],
        }
    }
}
