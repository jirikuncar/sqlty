//! The signatures of each dialect's built-in functions: parameters, result and the page of
//! the vendor documentation, compiled from `functions/<dialect>.txt` (see
//! `scripts/generate_function_catalog.py`).
//!
//! ```
//! use sqlty_sql::signatures::signatures;
//! use sqlty_sql::Dialect;
//!
//! let found = signatures(Dialect::POSTGRES, "LTRIM");
//! let text = found.iter().find(|s| s.label.contains("string: text")).unwrap();
//! assert_eq!(text.label, "ltrim(string: text[, characters: text]) -> text");
//! assert_eq!(text.parameter_label(1), Some("characters: text"));
//! assert!(text.accepts(1) && text.accepts(2) && !text.accepts(3));
//! assert_eq!(
//!     text.url(),
//!     "https://www.postgresql.org/docs/19/functions-string.html#FUNCTIONS-STRING-SQL"
//! );
//! ```

use crate::analyzer::SqlDialect;

/// One overload of a built-in function.
#[derive(Debug, PartialEq, Eq)]
pub struct Signature {
    /// The name, lower case.
    pub name: &'static str,
    /// The overload as the documentation writes it: `name(parameters) -> result`, or
    /// `name(parameters)`.
    pub label: &'static str,
    /// The result type, `setof ...` for a set-returning function; empty when the documentation
    /// gives none.
    pub returns: &'static str,
    /// The parameters, in order.
    pub parameters: &'static [Parameter],
    /// How many parameters a call must pass.
    pub required: usize,
    /// Whether the last parameter repeats.
    pub variadic: bool,
    dialect: SqlDialect,
    page: &'static str,
    since: &'static [u32],
}

/// One parameter of a [`Signature`].
#[derive(Debug, PartialEq, Eq)]
pub struct Parameter {
    /// Its name, when the documentation gives one.
    pub name: Option<&'static str>,
    /// The bytes of [`Signature::label`] that write it.
    pub label: (usize, usize),
    /// Whether a call may leave it out.
    pub optional: bool,
}

pub(crate) struct Catalog {
    signatures: &'static [Signature],
}

include!(concat!(env!("OUT_DIR"), "/function_catalog.rs"));

impl Signature {
    /// Whether a call with `count` arguments fits this overload.
    pub fn accepts(&self, count: usize) -> bool {
        count >= self.required && (self.variadic || count <= self.parameters.len())
    }

    /// The parameter argument `index` (from 0) of a call binds to; `None` past the last
    /// parameter of an overload that does not repeat it.
    pub fn parameter(&self, index: usize) -> Option<usize> {
        match self.parameters.len() {
            0 => None,
            len if index < len => Some(index),
            len => self.variadic.then_some(len - 1),
        }
    }

    /// How [`Signature::label`] writes parameter `index`.
    pub fn parameter_label(&self, index: usize) -> Option<&'static str> {
        let (start, end) = self.parameters.get(index)?.label;
        self.label.get(start..end)
    }

    pub(crate) fn page(&self) -> &'static str {
        self.page
    }

    pub(crate) fn is_type_io(&self) -> bool {
        self.page == "xtypes.html"
    }

    pub(crate) fn since(&self) -> &'static [u32] {
        self.since
    }

    /// The page of the vendor documentation that describes the function, in its newest
    /// version.
    pub fn url(&self) -> String {
        self.url_for(0)
    }

    pub(crate) fn url_for(&self, oldest: u32) -> String {
        let since = crate::analyzer::versions::release(self.since);
        crate::docs::link(self.dialect, self.page, since, oldest)
    }
}

fn catalogs(dialect: SqlDialect) -> &'static [&'static Catalog] {
    static PG: [&Catalog; 1] = [&POSTGRES];
    static DUCK: [&Catalog; 1] = [&DUCKDB];
    static MY: [&Catalog; 1] = [&MYSQL];
    static MARIA: [&Catalog; 1] = [&MARIADB];
    static CRDB: [&Catalog; 1] = [&COCKROACHDB];
    static SQ: [&Catalog; 1] = [&SQLITE];
    match dialect {
        SqlDialect::COCKROACHDB => &CRDB,
        SqlDialect::Postgres(_) | SqlDialect::Other("generic") => &PG,
        SqlDialect::Other("duckdb") => &DUCK,
        SqlDialect::MYSQL => &MY,
        SqlDialect::MARIADB => &MARIA,
        SqlDialect::Sqlite => &SQ,
        _ => &[],
    }
}

/// The overloads of the built-in function `name` of `dialect`, case-insensitively; empty
/// for a function the catalog does not list. O(log n) in the size of the catalog.
pub fn signatures(dialect: SqlDialect, name: &str) -> &'static [Signature] {
    for catalog in catalogs(dialect) {
        let all = catalog.signatures;
        let start = all.partition_point(|s| cmp_folded(s.name, name).is_lt());
        let same = |s: &&Signature| cmp_folded(s.name, name).is_eq();
        let overloads = all[start..].iter().take_while(same).count();
        if overloads > 0 {
            return &all[start..start + overloads];
        }
    }
    &[]
}

pub(crate) fn set_returning(dialect: SqlDialect) -> Vec<&'static str> {
    let mut names: Vec<&str> = catalogs(dialect)
        .iter()
        .flat_map(|catalog| catalog.signatures)
        .filter(|s| s.returns.starts_with("setof ") || s.returns.starts_with("TABLE"))
        .map(|s| s.name)
        .collect();
    names.dedup();
    names
}

/// The built-in functions of `dialect` whose name starts with `prefix`, case-insensitively,
/// by name, each as its overloads. O(log n) in the size of the catalog, then O(1) per overload.
pub fn with_prefix(
    dialect: SqlDialect,
    prefix: &str,
) -> impl Iterator<Item = &'static [Signature]> + '_ {
    catalogs(dialect).iter().flat_map(move |catalog| {
        let all = catalog.signatures;
        let mut rest = &all[all.partition_point(|s| cmp_folded(s.name, prefix).is_lt())..];
        std::iter::from_fn(move || {
            let first = rest.first().filter(|s| {
                s.name
                    .get(..prefix.len())
                    .is_some_and(|head| cmp_folded(head, prefix).is_eq())
            })?;
            let (found, tail) = rest.split_at(rest.partition_point(|s| s.name == first.name));
            rest = tail;
            Some(found)
        })
    })
}

fn cmp_folded(lower: &str, name: &str) -> std::cmp::Ordering {
    lower
        .bytes()
        .cmp(name.bytes().map(|b| b.to_ascii_lowercase()))
}
